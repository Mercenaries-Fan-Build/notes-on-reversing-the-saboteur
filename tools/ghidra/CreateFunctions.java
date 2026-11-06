// Create a function at every VA of a seed list, as a postScript on a saved program opened writable
// (functions auto-analysis did not create; the headless run saves the program). Run on a program
// opened -readOnly it is a dry run: the rows say what would happen and nothing is saved.
//
// Args: <seeds.tsv> <out.tsv>
//   seeds.tsv  TSV whose header has a `va` column, one 0x%08x VA per row (sab_probe ghidra-seeds
//              writes it). A missing or unreadable file, a header without `va`, a row with a
//              different field count, a VA that is not 0x + 8 hex digits and a repeated VA stop the
//              script before anything is changed.
//   out.tsv    written (must not exist), one row per seed in address order:
//              va, disassembled (yes when this script disassembled the seed), result
//              (created | existing | refused), body_size (the function's address count; - when
//              refused), detail (why a seed was refused, the function a created seed split, or -).
//
// Every seed is decided against the program as it was before the script ran:
//   existing  a function starts at the VA.
//   refused   the VA is not in memory, lies inside the body of a function that existed before the
//             script ran (the seed list is evidence of a function start, the existing body is
//             Ghidra's analysis; the conflict is reported, not resolved), lies inside an
//             instruction that does not start there, lies inside defined data, has no instruction
//             after disassembly, or Ghidra creates no function there.
//   created   otherwise. Seeds are created in address order; a seed inside the body of a function
//             another seed created in this run splits that function (both are seed starts), and
//             the detail names it.
// Each created function is queued for analysis (AutoAnalysisManager.functionDefined); run
// AnalyzeChanges.java after this script in the same session to analyse them. The last line printed
// is "CreateFunctions: <n> seeds: created <c> (<s> splitting a seed function), existing <e>,
// refused <r>, disassembled <d>".
// @category Saboteur
import ghidra.app.plugin.core.analysis.AutoAnalysisManager;
import ghidra.app.script.GhidraScript;
import ghidra.program.model.address.Address;
import ghidra.program.model.listing.Data;
import ghidra.program.model.listing.Function;
import ghidra.program.model.listing.Instruction;
import ghidra.program.model.listing.Listing;

import java.io.File;
import java.io.IOException;
import java.io.PrintWriter;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Paths;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.TreeMap;

public class CreateFunctions extends GhidraScript {
    private static final String USAGE = "<seeds.tsv> <out.tsv>";

    private static final class Row {
        String disassembled = "no";
        String result;
        String bodySize = "-";
        String detail = "-";
    }

    private static String hex(Address a) {
        return String.format("0x%08x", a.getOffset());
    }

    private static String named(Function f) {
        return f.getName() + " @" + hex(f.getEntryPoint());
    }

    // The seed VAs of the `va` column, in address order.
    private TreeMap<Long, Integer> readSeeds(String path) {
        List<String> lines;
        try {
            lines = Files.readAllLines(Paths.get(path), StandardCharsets.UTF_8);
        } catch (IOException e) {
            throw new IllegalArgumentException("seed list " + path + " cannot be read: " + e);
        }
        if (lines.isEmpty()) throw new IllegalArgumentException("seed list " + path + " is empty");
        String[] header = lines.get(0).split("\t", -1);
        int col = -1;
        for (int i = 0; i < header.length; i++) if (header[i].equals("va")) col = i;
        if (col < 0) throw new IllegalArgumentException(path + ":1: the header has no va column");
        TreeMap<Long, Integer> seeds = new TreeMap<>();
        for (int i = 1; i < lines.size(); i++) {
            String[] f = lines.get(i).split("\t", -1);
            String where = path + ":" + (i + 1);
            if (f.length != header.length) {
                throw new IllegalArgumentException(where + ": " + f.length + " fields, the header has " + header.length);
            }
            if (!f[col].matches("0x[0-9a-fA-F]{8}")) {
                throw new IllegalArgumentException(where + ": va '" + f[col] + "' is not 0x + 8 hex digits");
            }
            Integer prev = seeds.put(Long.parseLong(f[col].substring(2), 16), i + 1);
            if (prev != null) throw new IllegalArgumentException(where + ": va " + f[col] + " repeats line " + prev);
        }
        return seeds;
    }

    @Override
    public void run() throws Exception {
        String[] args = getScriptArgs();
        if (args.length != 2) {
            throw new IllegalArgumentException("expected 2 script arguments, got " + args.length
                + "; usage: CreateFunctions.java " + USAGE);
        }
        TreeMap<Long, Integer> seeds = readSeeds(args[0]);
        File out = new File(args[1]);
        if (out.exists()) throw new IllegalArgumentException("output already exists: " + out);
        Listing listing = currentProgram.getListing();
        AutoAnalysisManager mgr = AutoAnalysisManager.getAnalysisManager(currentProgram);

        // Decide existing and refused against the program before any change.
        TreeMap<Long, Row> rows = new TreeMap<>();
        for (long va : seeds.keySet()) {
            Address a = toAddr(va);
            Row r = new Row();
            rows.put(va, r);
            if (!currentProgram.getMemory().contains(a)) {
                r.result = "refused";
                r.detail = "not in program memory";
                continue;
            }
            Function f = getFunctionAt(a);
            if (f != null) {
                r.result = "existing";
                r.bodySize = Long.toString(f.getBody().getNumAddresses());
                continue;
            }
            Function host = getFunctionContaining(a);
            if (host != null) {
                r.result = "refused";
                r.detail = "inside the body of " + named(host) + ", which existed before this run";
                continue;
            }
            Instruction in = listing.getInstructionContaining(a);
            if (in != null && !in.getMinAddress().equals(a)) {
                r.result = "refused";
                r.detail = "inside the instruction at " + hex(in.getMinAddress()) + " (" + in + ")";
                continue;
            }
            Data d = listing.getDefinedDataContaining(a);
            if (d != null) {
                r.result = "refused";
                r.detail = "inside data " + d.getDataType().getName() + " at " + hex(d.getMinAddress());
            }
        }

        Set<Long> createdHere = new HashSet<>();
        int dis = 0, created = 0, splits = 0, existing = 0, refused = 0;
        for (var e : rows.entrySet()) {
            Row r = e.getValue();
            if (r.result != null) continue;
            Address a = toAddr(e.getKey());
            if (getInstructionAt(a) == null) {
                disassemble(a);
                dis++;
                r.disassembled = "yes";
                if (getInstructionAt(a) == null) {
                    r.result = "refused";
                    r.detail = "no instruction at the VA after disassembly";
                    continue;
                }
            }
            Function host = getFunctionContaining(a);
            if (host != null && !createdHere.contains(host.getEntryPoint().getOffset())) {
                r.result = "refused";
                r.detail = "inside the body of " + named(host) + ", which no seed created";
                continue;
            }
            Function f = createFunction(a, null);
            if (f == null) {
                r.result = "refused";
                r.detail = "Ghidra created no function";
                continue;
            }
            mgr.functionDefined(f.getBody());
            createdHere.add(e.getKey());
            r.result = "created";
            if (host != null) {
                r.detail = "split " + named(host) + ", created by this run";
                splits++;
            }
        }

        try (PrintWriter w = new PrintWriter(out, "UTF-8")) {
            w.println("va\tdisassembled\tresult\tbody_size\tdetail");
            for (var e : rows.entrySet()) {
                Row r = e.getValue();
                if (r.result.equals("created")) {
                    Function f = getFunctionAt(toAddr(e.getKey()));
                    if (f == null) {
                        throw new IllegalStateException(String.format("0x%08x: created, but no function starts there after the run", e.getKey()));
                    }
                    r.bodySize = Long.toString(f.getBody().getNumAddresses());
                    created++;
                } else if (r.result.equals("existing")) {
                    existing++;
                } else {
                    refused++;
                }
                w.println(String.format("0x%08x\t%s\t%s\t%s\t%s", e.getKey(), r.disassembled, r.result, r.bodySize, r.detail));
            }
            if (w.checkError()) throw new IllegalStateException("writing " + out + " failed");
        }
        println("CreateFunctions: " + rows.size() + " seeds: created " + created + " (" + splits
            + " splitting a seed function), existing " + existing + ", refused " + refused
            + ", disassembled " + dis + " -> " + out);
    }
}
