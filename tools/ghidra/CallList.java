// The call list of a function's instructions and a thunk's target, shared by ExportFunctions.java
// and GhidraBridge.java (not a script: Ghidra compiles the script directory as one bundle, so both
// scripts see this class). It handles x86 PE programs only; any other processor stops the script.
//
// Entries ("callees"), in instruction order, duplicates kept, one per call instruction:
//   "0x%08x"               a direct call's target in the image, including a thunk whose chain ends
//                          in the image or in Ghidra's "<EXTERNAL>" library
//   "ext:<library>!<name>" a call to an import (Ghidra's external space), or to a thunk whose chain
//                          ends at an import in a named library. <name> is the import's label; an
//                          ordinal import (label "Ordinal_<n>") is named from the ordinal table.
//   "*0x%08x"              an indirect call with no flow, through the memory slot at that address
//   "*stack:<signed hex>"  an indirect call through a stack variable at that frame offset
//   "?"                    an indirect call with no reference Ghidra resolved
// Every case these rules do not cover stops the script with a message naming the instruction.
//
// The ordinal table (tools/ghidra/pe_import_ordinals.tsv, written by `sab_probe pe-ordinals`) has
// `#` comment lines and rows "<library as Ghidra names it>\t<ordinal>\t<name>\t<sha256 of the DLL>".
import ghidra.program.flatapi.FlatProgramAPI;
import ghidra.program.model.address.Address;
import ghidra.program.model.lang.OperandType;
import ghidra.program.model.lang.Register;
import ghidra.program.model.listing.Function;
import ghidra.program.model.listing.Instruction;
import ghidra.program.model.listing.Library;
import ghidra.program.model.listing.Program;
import ghidra.program.model.symbol.ExternalLocation;
import ghidra.program.model.symbol.RefType;
import ghidra.program.model.symbol.Reference;
import ghidra.program.model.symbol.Symbol;
import ghidra.program.model.symbol.SymbolUtilities;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

public class CallList {
    private final Program currentProgram;
    private final String ordinalTablePath;

    // Export name per "<library>\t<ordinal>", from the ordinal table.
    private final Map<String, String> ordinalNames = new HashMap<>();

    // Loads the ordinal table at ordinalTablePath for api's current program. A program whose
    // processor is not x86 stops the script.
    public CallList(FlatProgramAPI api, String ordinalTablePath) throws Exception {
        this.currentProgram = api.getCurrentProgram();
        this.ordinalTablePath = ordinalTablePath;
        String processor = currentProgram.getLanguage().getProcessor().toString();
        if (!processor.equals("x86")) {
            throw new IllegalArgumentException(currentProgram.getName() + " is a " + processor
                + " program; CallList handles x86 PE programs only");
        }
        loadOrdinalTable(ordinalTablePath);
    }

    // Appends the call-list entries of instruction m to callees (a call instruction adds at least
    // one; any other instruction adds none) and returns the number of calls m counts (1 or 0).
    public int addCallees(Instruction m, Function f, List<String> callees) throws Exception {
        if (!m.getFlowType().isCall()) return 0;
        Address[] flows = m.getFlows();
        if (flows.length > 0) {
            for (Address t : flows) callees.add(flowCalleeText(m, t));
        } else {
            boolean slot = false;
            for (Reference r : m.getReferencesFrom()) {
                if (r.getReferenceType().isData() || r.getReferenceType().isIndirect()) {
                    callees.add(slotText(m, r));
                    slot = true;
                }
            }
            if (!slot) callees.add("?");
        }
        return 1;
    }

    // Signed hex of a stack frame offset: "-0x68", "0x10", "0x0".
    private static String signedHex(long v) {
        return v < 0 ? "-0x" + Long.toHexString(-v) : "0x" + Long.toHexString(v);
    }

    // Whether operand i of ins is a register ("call esp") or a memory operand with an index
    // register (two or more registers among its objects, "call [esp+ebx*4+disp]").
    private static boolean registerOrIndexed(Instruction ins, int i) {
        if (i < 0 || i >= ins.getNumOperands()) return false;
        if (OperandType.isRegister(ins.getOperandType(i))) return true;
        int regs = 0;
        for (Object o : ins.getOpObjects(i)) {
            if (o instanceof Register) regs++;
        }
        return regs >= 2;
    }

    // Callee text for one data or indirect reference r of a call with no flow. Memory: "*0xSLOT";
    // stack READ: "*stack:<signed hex offset>"; stack DATA on a register or index-register
    // operand: "?". Stops the script, naming the call, on any other stack reference and on any
    // other address space (an external reference among them).
    private String slotText(Instruction call, Reference r) {
        Address to = r.getToAddress();
        if (to.isMemoryAddress()) return "*" + addrHex(to);
        if (to.isStackAddress()) {
            RefType rt = r.getReferenceType();
            if (rt == RefType.READ) return "*stack:" + signedHex(to.getOffset());
            if (rt == RefType.DATA && registerOrIndexed(call, r.getOperandIndex())) return "?";
            throw new IllegalStateException("call '" + call + "' at " + call.getAddress()
                + " carries a stack " + rt + " reference to " + to + " on operand "
                + r.getOperandIndex() + ", which is neither a READ nor a DATA reference on a"
                + " register or index-register operand");
        }
        throw new IllegalStateException("call '" + call + "' at " + call.getAddress()
            + " carries a " + r.getReferenceType() + " reference into address space '"
            + to.getAddressSpace().getName() + "' (" + to + "), which is not handled");
    }

    // Reads the ordinal table at path into ordinalNames. Stops the script, naming the file and
    // line, on a row that is not four tab-separated fields (non-empty library and name, a
    // non-negative decimal ordinal, a 64-hex-digit sha256) or that repeats a library and ordinal.
    private void loadOrdinalTable(String path) throws Exception {
        List<String> lines = Files.readAllLines(Paths.get(path), StandardCharsets.UTF_8);
        for (int i = 0; i < lines.size(); i++) {
            String line = lines.get(i);
            if (line.isEmpty() || line.startsWith("#")) continue;
            String where = path + ":" + (i + 1);
            String[] f = line.split("\t", -1);
            if (f.length != 4 || f[0].isEmpty() || f[2].isEmpty()
                    || !f[1].matches("[0-9]+") || !f[3].matches("[0-9a-f]{64}")) {
                throw new IllegalArgumentException("ordinal table row " + where + " is not"
                    + " <library>\\t<ordinal>\\t<name>\\t<sha256>: '" + line + "'");
            }
            String key = f[0] + "\t" + Integer.parseInt(f[1]);
            if (ordinalNames.put(key, f[2]) != null) {
                throw new IllegalArgumentException("ordinal table row " + where + " repeats "
                    + f[0] + " ordinal " + f[1]);
            }
        }
    }

    public static String hex(byte[] b) {
        StringBuilder sb = new StringBuilder(b.length * 2);
        for (byte x : b) sb.append(String.format("%02x", x & 0xff));
        return sb.toString();
    }

    public static String addrHex(Address a) {
        return String.format("0x%08x", a.getOffset());
    }

    // Callee text for a call target: "0xADDR" for a memory address; "ext:<library>!<name>" for an
    // address in external space (an imported function), from the external location's library name
    // and label. Stops the script, naming the call and target, when the external target has no
    // symbol, no external location, an empty label, or an empty or unknown ("<EXTERNAL>") library.
    private String calleeText(Instruction call, Address t) {
        if (!t.isExternalAddress()) return addrHex(t);
        Symbol sym = currentProgram.getSymbolTable().getPrimarySymbol(t);
        if (sym == null) {
            throw new IllegalStateException("call '" + call + "' at " + call.getAddress()
                + " targets external address " + t + " with no symbol");
        }
        ExternalLocation el = currentProgram.getExternalManager().getExternalLocation(sym);
        if (el == null) {
            throw new IllegalStateException("call '" + call + "' at " + call.getAddress()
                + " targets external address " + t + " (symbol '" + sym.getName(true)
                + "') with no external location");
        }
        return extText("call '" + call + "' at " + call.getAddress() + " targets " + t, el);
    }

    // Callee text for a direct call flow target: a thunk function at t whose thunk chain ends at an
    // external function in a named library gives "ext:<library>!<name>" of that external function;
    // a thunk whose chain ends at an in-image function, or at an external function in Ghidra's
    // unknown library ("<EXTERNAL>"), gives the thunk's "0xADDR"; any other target gives
    // calleeText(call, t). Stops the script, naming the call and thunk, when the thunk has no
    // thunked function or the external function at the end of the chain has no external location.
    private String flowCalleeText(Instruction call, Address t) {
        if (!t.isMemoryAddress()) return calleeText(call, t);
        Function tf = currentProgram.getFunctionManager().getFunctionAt(t);
        if (tf == null || !tf.isThunk()) return calleeText(call, t);
        Function end = tf.getThunkedFunction(true);
        if (end == null) {
            throw new IllegalStateException("call '" + call + "' at " + call.getAddress()
                + " targets thunk " + tf.getName(true) + " at " + t + " with no thunked function");
        }
        if (!end.isExternal()) return addrHex(t);
        ExternalLocation el = end.getExternalLocation();
        if (el == null) {
            throw new IllegalStateException("call '" + call + "' at " + call.getAddress()
                + " targets thunk " + tf.getName(true) + " at " + t + " whose thunked external"
                + " function " + end.getName(true) + " has no external location");
        }
        if (Library.UNKNOWN.equals(el.getLibraryName())) return addrHex(t);
        return extText("call '" + call + "' at " + call.getAddress() + " targets " + t, el);
    }

    // The thunk target of thunk function f: "0x%08x" of the thunked function's entry when it is in
    // the image; for an external function, "ext:<library>!<name>" (extText) when it is in a named
    // library, and "0x%08x" of the external location's address when it is in Ghidra's
    // "<EXTERNAL>" library (a jump to an absolute address outside the image, "EXT_FUN_<addr>"). A
    // thunk with no thunked function, an external function with no external location, and an
    // "<EXTERNAL>" location with no address stop the script.
    public String thunkTarget(Function f) {
        Address entry = f.getEntryPoint();
        Function t = f.getThunkedFunction(false);
        if (t == null) {
            throw new IllegalStateException("thunk " + f.getName(true) + " at " + entry
                + " has no thunked function");
        }
        if (!t.isExternal()) return addrHex(t.getEntryPoint());
        ExternalLocation el = t.getExternalLocation();
        if (el == null) {
            throw new IllegalStateException("thunk " + f.getName(true) + " at " + entry
                + " thunks external function " + t.getName(true) + " with no external location");
        }
        if (Library.UNKNOWN.equals(el.getLibraryName())) {
            Address ea = el.getAddress();
            if (ea == null) {
                throw new IllegalStateException("thunk " + f.getName(true) + " at " + entry
                    + " thunks " + t.getName(true) + " in library " + Library.UNKNOWN
                    + " with no address");
            }
            return addrHex(ea);
        }
        return extText("thunk " + f.getName(true) + " at " + entry + " thunks " + t.getName(true), el);
    }

    // "ext:<library>!<name>" for the external location el. <name> is the label, or for an ordinal
    // label ("Ordinal_<n>") the ordinal table's name for the library and ordinal. Stops the script,
    // with site naming what reaches el, on an empty label, an empty or unknown ("<EXTERNAL>")
    // library, or an ordinal label whose library and ordinal the table does not name.
    public String extText(String site, ExternalLocation el) {
        String lib = el.getLibraryName();
        String label = el.getLabel();
        if (lib == null || lib.isEmpty() || Library.UNKNOWN.equals(lib)
                || label == null || label.isEmpty()) {
            throw new IllegalStateException(site + " whose import has library '" + lib
                + "' and label '" + label + "'");
        }
        int ordinal = SymbolUtilities.getOrdinalValue(label);
        if (ordinal < 0) return "ext:" + lib + "!" + label;
        String name = ordinalNames.get(lib + "\t" + ordinal);
        if (name == null) {
            throw new IllegalStateException(site + ", import " + lib + " ordinal " + ordinal + " ('" + label
                + "'), which the ordinal table " + ordinalTablePath + " does not name");
        }
        return "ext:" + lib + "!" + name;
    }
}
