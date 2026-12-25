// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * The answer key of the Rust version: what the Java version reads from the sample files, how it cuts sentences, the
 * matches and scores it finds, the findings of its QA and the files it writes. It only calls the installed program's
 * own classes and changes nothing in it. See tools/answer-key/README.md.
 *
 * It is in the package org.omegat.workspace.jobs because QaJob's glossary reader is only visible there.
 */
package org.omegat.workspace.jobs;

import java.io.BufferedWriter;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.stream.Stream;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;

import com.fasterxml.jackson.databind.ObjectMapper;
import com.fasterxml.jackson.databind.SerializationFeature;

import org.languagetool.JLanguageTool;
import org.omegat.core.Core;
import org.omegat.core.data.CoreState;
import org.omegat.core.data.EntryKey;
import org.omegat.core.data.IProject;
import org.omegat.core.data.NotLoadedProject;
import org.omegat.core.data.PrepareTMXEntry;
import org.omegat.core.data.ProjectProperties;
import org.omegat.core.data.ProtectedPart;
import org.omegat.core.data.RealProject;
import org.omegat.core.data.RuntimePreferenceStore;
import org.omegat.core.data.SourceTextEntry;
import org.omegat.core.data.TMXEntry;
import org.omegat.core.qa.QaCheck;
import org.omegat.core.qa.QaEngine;
import org.omegat.core.qa.QaIssue;
import org.omegat.core.qa.QaProfile;
import org.omegat.core.qa.QaSegment;
import org.omegat.core.segmentation.SRX;
import org.omegat.core.segmentation.SRXManager;
import org.omegat.core.segmentation.Segmenter;
import org.omegat.filters2.master.FilterMaster;
import org.omegat.filters2.master.PluginUtils;
import org.omegat.filters2.perfile.PerFileSettings;
import org.omegat.gui.qa.ProjectQa;
import org.omegat.languagetools.LanguageClassBroker;
import org.omegat.languagetools.LanguageDataBroker;
import org.omegat.tokenizer.ITokenizer;
import org.omegat.util.Language;
import org.omegat.util.Preferences;
import org.omegat.util.ProjectFileStorage;
import org.omegat.workspace.SegmentRow;
import org.omegat.workspace.SegmentTable;
import org.omegat.workspace.Workspace;
import org.omegat.workspace.WorkspaceFiles;
import org.omegat.workspace.tm.Analysis;
import org.omegat.workspace.tm.Concordance;
import org.omegat.workspace.tm.FuzzyIndex;
import org.omegat.workspace.tm.Scorer;
import org.omegat.workspace.tm.SharedTms;
import org.omegat.workspace.tm.TmEntry;

public final class AnswerKey {

    /** Changes when the key's files or what is in them change. */
    private static final int VERSION = 1;

    private static final String OPEN = "\u00AB\u00F1 ";
    private static final String CLOSE = " \u5B57\u00BB";

    private static final ObjectMapper JSON = new ObjectMapper()
            .configure(SerializationFeature.ORDER_MAP_ENTRIES_BY_KEYS, false);

    private final File samples;
    private final File tool;
    private final File out;
    private final File work;
    /** What was made, for about.json. */
    private final Map<String, Object> counts = new LinkedHashMap<>();
    private final List<Map<String, Object>> documents = new ArrayList<>();
    private final List<SegmentTable> tables = new ArrayList<>();
    /** The filter chosen for every document of the project being made; null: the program's own choice. */
    private String choice;

    private AnswerKey(File samples, File tool, File out, File work) {
        this.samples = samples;
        this.tool = tool;
        this.out = out;
        this.work = work;
    }

    public static void main(String[] args) throws Exception {
        if (args.length != 4) {
            System.err.println("Needed: the samples folder, this tool's folder, the folder for the key, a work folder.");
            System.exit(2);
        }
        AnswerKey key = new AnswerKey(new File(args[0]).getAbsoluteFile(), new File(args[1]).getAbsoluteFile(),
                new File(args[2]).getAbsoluteFile(), new File(args[3]).getAbsoluteFile());
        key.start();
        int exit = 0;
        try {
            key.make();
        } catch (Throwable e) {
            e.printStackTrace();
            exit = 1;
        }
        System.exit(exit);
    }

    /** As Main starts the program for a job without windows. */
    private void start() throws Exception {
        org.omegat.util.SafeXmlInputFactory.install();
        System.setProperty("com.sun.xml.bind.v2.bytecode.ClassTailor.noOptimize", "true");
        File config = new File(work, "config");
        Files.createDirectories(config.toPath());
        RuntimePreferenceStore store = RuntimePreferenceStore.getInstance();
        store.setConfigDir(config.getPath());
        store.setQuietMode(true);
        store.setProjectLockingDisabled();
        store.setLocationSaveDisable();
        store.setNoTeam();
        org.omegat.util.UiLanguage.apply(java.util.Locale.ENGLISH);
        Preferences.init();
        JLanguageTool.setClassBrokerBroker(new LanguageClassBroker());
        JLanguageTool.setDataBroker(new LanguageDataBroker());
        Map<String, String> params = new TreeMap<>();
        PluginUtils.loadPlugins(params);
        FilterMaster.setFilterClasses(PluginUtils.getFilterClasses());
        Preferences.initFilters();
        Preferences.initSegmentation();
        Core.initializeConsole(params);
    }

    private void make() throws Exception {
        List<File> english = new ArrayList<>();
        List<File> arabic = new ArrayList<>();
        for (File f : listed(new File(samples, "documents"))) {
            (f.getName().contains("arabic") ? arabic : english).add(f);
        }
        say("Documents, English to Spanish (Argentina)");
        project("en-es", "en", "es-AR", english, true);
        // the workbook as a plain Excel file: by default the Multilingual filter takes it and guesses its columns
        List<File> books = english.stream().filter(f -> f.getName().startsWith("03")).toList();
        choice = "net.sf.okapi.lib.omegat.OpenXMLFilter";
        project("en-es-plain-excel", "en", "es-AR", books, false);
        choice = null;
        say("Documents, Arabic to English");
        project("ar-en", "ar", "en", arabic, false);
        say("Small samples of other formats, English to Spanish");
        project("formats", "en", "es-ES", List.of(listed(new File(tool, "formats"))), false);
        json("documents.json", documents);
        counts.put("documents", documents.size());

        say("Sentences");
        sentences();
        say("Translation memories");
        memories();
        say("QA");
        qaCases();
        about();
        say("Done");
    }

    // ------------------------------------------------------------------ documents

    private void project(String name, String source, String target, List<File> files, boolean checked)
            throws Exception {
        if (files.isEmpty()) {
            return;
        }
        File root = newProject(name, source, target, files);
        RealProject p = open(root, target);
        for (IProject.FileInfo fi : p.getProjectFiles()) {
            segments(p, name, target, fi, original(files, fi));
        }
        write(p, files, name, "untranslated");
        if (checked) {
            qaOfDocuments(p);
        }
        close(p);

        root = newProject(name + "-marked", source, target, files);
        p = open(root, target);
        for (SourceTextEntry ste : p.getAllEntries()) {
            if (translatable(ste.getSrcText())) {
                PrepareTMXEntry te = new PrepareTMXEntry(ste.getSrcText(), mark(ste.getSrcText()));
                p.setTranslation(ste, te, true, null);
            }
        }
        write(p, files, name, "marked");
        close(p);
    }

    private File newProject(String name, String source, String target, List<File> files) throws Exception {
        File root = new File(work, name);
        Workspace ws = new Workspace();
        ws.name = name;
        ws.sourceLanguage = source;
        ws.targetLanguages.add(target);
        ws.people.add(new Workspace.Member("key", "Answer key", true));
        WorkspaceFiles.create(root, ws);
        for (File f : files) {
            WorkspaceFiles.addDocument(root, ws, f, f.getName(), "key", "2026-12-24T00:00");
        }
        if (choice != null) {
            File settings = new File(root, WorkspaceFiles.SETTINGS);
            PerFileSettings chosen = PerFileSettings.load(settings);
            for (File f : files) {
                chosen.put(f.getName(), choice, new LinkedHashMap<>());
            }
            chosen.save(settings);
        }
        return root;
    }

    private static RealProject open(File root, String target) throws Exception {
        ProjectProperties props = ProjectFileStorage
                .loadProjectProperties(WorkspaceFiles.languageFolder(root, target).getAbsoluteFile());
        props.verifyProject();
        RealProject p = new RealProject(props);
        Core.setProject(p);
        p.loadProject(true);
        if (!p.isProjectLoaded()) {
            throw new IOException("The project " + root + " could not be opened.");
        }
        return p;
    }

    private static void close(RealProject p) {
        p.closeProject();
        Core.setProject(new NotLoadedProject());
    }

    /** One line per segment, in the order of the document. */
    private void segments(RealProject p, String project, String target, IProject.FileInfo fi, File original)
            throws Exception {
        String document = fi.filePath.replace('\\', '/');
        List<SegmentTable.Source> rows = new ArrayList<>();
        for (SourceTextEntry ste : fi.entries) {
            EntryKey k = ste.getKey();
            // as ImportJob makes a document's table
            rows.add(new SegmentTable.Source(k.id, k.sourceText, translationOf(p, ste), k.prev == null ? "" : k.prev,
                    k.next == null ? "" : k.next, k.path).withTags(ImportJob.tagsOf(ste)));
        }
        SegmentTable table = SegmentTable.of(document, target, rows);
        int words = 0;
        int translated = 0;
        try (Lines lines = new Lines("segments/" + project + "/" + document + ".jsonl")) {
            for (int i = 0; i < fi.entries.size(); i++) {
                SourceTextEntry ste = fi.entries.get(i);
                SegmentRow row = table.rows().get(i);
                Map<String, Object> m = new LinkedHashMap<>();
                m.put("n", row.n);
                m.put("source", ste.getSrcText());
                put(m, "id", ste.getKey().id);
                put(m, "path", ste.getKey().path);
                put(m, "prev", ste.getKey().prev);
                put(m, "next", ste.getKey().next);
                if (ste.isParagraphStart()) {
                    m.put("paragraph", true);
                }
                List<Object> tags = new ArrayList<>();
                for (ProtectedPart part : ste.getProtectedParts()) {
                    Map<String, Object> t = new LinkedHashMap<>();
                    t.put("text", part.getTextInSourceSegment());
                    put(t, "code", part.getDetailsFromSourceFile());
                    put(t, "inWords", part.getReplacementWordsCountCalculation());
                    put(t, "inMatches", part.getReplacementMatchCalculation());
                    tags.add(t);
                }
                if (!tags.isEmpty()) {
                    m.put("tags", tags);
                }
                m.put("words", row.words);
                put(m, "translation", ste.getSourceTranslation());
                if (ste.isSourceTranslationFuzzy()) {
                    m.put("fuzzy", true);
                }
                put(m, "comment", ste.getComment());
                if (ste.getRawProperties().length > 0) {
                    m.put("properties", ste.getRawProperties());
                }
                m.put("key", row.key);
                lines.add(m);
                words += row.words;
                translated += row.isTranslated() ? 1 : 0;
            }
        }
        if ("en-es".equals(project)) {
            tables.add(table);
        }
        Map<String, Object> d = new LinkedHashMap<>();
        d.put("document", document);
        d.put("sha256", sha256(original));
        d.put("project", project);
        d.put("filter", fi.filterClass.getName());
        d.put("format", fi.filterFileFormatName);
        put(d, "encoding", fi.fileEncoding);
        d.put("segments", fi.entries.size());
        d.put("words", words);
        d.put("translated", translated);
        documents.add(d);
        System.out.println("  " + document + ": " + fi.entries.size() + " segments, " + words + " words ("
                + fi.filterFileFormatName + ")");
    }

    private static String translationOf(RealProject p, SourceTextEntry ste) {
        TMXEntry te = p.getTranslationInfo(ste);
        if (te != null && te.isTranslated()) {
            return te.translation;
        }
        return ste.getSourceTranslation() != null && !ste.isSourceTranslationFuzzy() ? ste.getSourceTranslation()
                : null;
    }

    /** The files the program writes, kept whole, and how they differ from the originals. */
    private void write(RealProject p, List<File> files, String project, String kind) throws Exception {
        p.compileProject(".*", false);
        File made = new File(p.getProjectProperties().getTargetRoot());
        for (IProject.FileInfo fi : p.getProjectFiles()) {
            String document = fi.filePath.replace('\\', '/');
            Map<String, Object> d = documents.stream().filter(x -> document.equals(x.get("document"))
                    && project.equals(x.get("project"))).findFirst().orElseThrow();
            Map<String, Object> e = new LinkedHashMap<>();
            d.put(kind, e);
            File from = new File(made, p.getTargetPathForSourceFile(fi.filePath));
            if (!from.isFile()) {
                e.put("written", false);
                System.out.println("  " + document + " (" + kind + "): not written");
                continue;
            }
            Path to = new File(out, "written/" + project + "/" + kind + "/" + document + "/" + from.getName()).toPath();
            Files.createDirectories(to.getParent());
            Files.copy(from.toPath(), to, StandardCopyOption.REPLACE_EXISTING);
            e.put("file", from.getName());
            File original = original(files, fi);
            e.put("sameAsOriginal", Files.mismatch(original.toPath(), from.toPath()) == -1);
            if (isZip(original)) {
                e.put("partsChanged", partsChanged(original, from));
            }
        }
    }

    private static File original(List<File> files, IProject.FileInfo fi) {
        return files.stream().filter(f -> f.getName().equals(fi.filePath)).findFirst().orElseThrow();
    }

    private static boolean isZip(File f) throws IOException {
        try (InputStream in = new FileInputStream(f)) {
            return in.read() == 'P' && in.read() == 'K';
        }
    }

    private static List<String> partsChanged(File a, File b) throws IOException {
        List<String> changed = new ArrayList<>();
        try (ZipFile x = new ZipFile(a); ZipFile y = new ZipFile(b)) {
            Set<String> names = new java.util.TreeSet<>();
            x.stream().map(ZipEntry::getName).forEach(names::add);
            y.stream().map(ZipEntry::getName).forEach(names::add);
            for (String n : names) {
                ZipEntry i = x.getEntry(n);
                ZipEntry j = y.getEntry(n);
                if (i == null || j == null) {
                    changed.add((i == null ? "new: " : "gone: ") + n);
                } else if (!Arrays.equals(x.getInputStream(i).readAllBytes(), y.getInputStream(j).readAllBytes())) {
                    changed.add(n);
                }
            }
        }
        return changed;
    }

    /** As the round-trip tests: the source's own spaces at both ends stay outside. */
    private static String mark(String s) {
        int from = 0;
        while (from < s.length() && Character.isWhitespace(s.charAt(from))) {
            from++;
        }
        int to = s.length();
        while (to > from && Character.isWhitespace(s.charAt(to - 1))) {
            to--;
        }
        return s.substring(0, from) + OPEN + s.substring(from, to) + CLOSE + s.substring(to);
    }

    private static boolean translatable(String s) {
        return s != null && !s.trim().isEmpty() && !s.startsWith("Project-Id-Version") && !s.contains("Content-Type:");
    }

    // ------------------------------------------------------------------ sentences

    private void sentences() throws Exception {
        SRX srx = SRXManager.getDefault();
        SRXManager.saveToSrx(srx, folder("sentences"));
        Segmenter segmenter = new Segmenter(srx);
        List<TmEntry> tm = tico().entries();
        int n = 0;
        try (Lines lines = new Lines("sentences/cases.jsonl")) {
            for (String line : Files.readAllLines(new File(tool, "sentences.tsv").toPath(), StandardCharsets.UTF_8)) {
                String[] c = line.split("\t", 2);
                if (c.length == 2 && !line.startsWith("#")) {
                    n += cut(lines, segmenter, c[0], c[1].replace("\\n", "\n"));
                }
            }
            // paragraphs of five real sentences, on both sides
            for (int i = 0; i + 5 <= tm.size(); i += 5) {
                List<String> source = new ArrayList<>();
                List<String> target = new ArrayList<>();
                for (TmEntry e : tm.subList(i, i + 5)) {
                    source.add(e.source);
                    target.add(e.target);
                }
                n += cut(lines, segmenter, "en", String.join(" ", source));
                n += cut(lines, segmenter, "es-AR", String.join(" ", target));
            }
        }
        counts.put("paragraphsCut", n);
    }

    private static int cut(Lines lines, Segmenter segmenter, String language, String paragraph) throws IOException {
        List<StringBuilder> spaces = new ArrayList<>();
        List<String> sentences = segmenter.segment(new Language(language), paragraph, spaces, new ArrayList<>());
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("language", language);
        m.put("paragraph", paragraph);
        m.put("sentences", sentences);
        lines.add(m);
        return 1;
    }

    // ------------------------------------------------------------------ translation memories

    private FuzzyIndex tico;

    private FuzzyIndex tico() throws IOException {
        if (tico == null) {
            tico = SharedTms.of(new File(samples, "tm/tico19-en-es-LA.tmx"), "tico19", "en", "es-AR").index;
        }
        return tico;
    }

    private void memories() throws Exception {
        List<TmEntry> entries = new ArrayList<>(tico().entries());
        entries("tm/tico19.entries.jsonl", entries);

        // 1,000 texts from that TM: one in four as it is, the others changed
        List<String> texts = new ArrayList<>();
        for (int i = 0; i < 1000; i++) {
            texts.add(changed(entries.get(i * entries.size() / 1000).source, i % 4, i));
        }
        search("tm/tico19.matches.jsonl", tico(), texts);

        // a TM of the interface texts already translated, searched with the untranslated ones: a real job's matches
        File made = new File(out, "tm/interface-en-es-AR.tmx");
        interfaceTm(made);
        FuzzyIndex ui = SharedTms.of(made, "interface", "en", "es-AR").index;
        entries("tm/interface.entries.jsonl", ui.entries());
        List<String> all = new ArrayList<>();
        for (SegmentTable t : tables) {
            if (t.document.startsWith("07") || t.document.startsWith("08") || t.document.startsWith("09")
                    || t.document.startsWith("10")) {
                t.rows().forEach(r -> all.add(r.source));
            }
        }
        List<String> distinct = new ArrayList<>(new java.util.LinkedHashSet<>(all));
        texts = new ArrayList<>();
        for (int i = 0; i < 1000 && !distinct.isEmpty(); i++) {
            texts.add(distinct.get((int) ((long) i * distinct.size() / 1000)));
        }
        search("tm/interface.matches.jsonl", ui, texts);

        words();
        concordance();
        analysis("tm/analysis-interface.json", ui);
        analysis("tm/analysis-tico19.json", tico());
    }

    private void entries(String name, List<TmEntry> entries) throws IOException {
        try (Lines lines = new Lines(name)) {
            for (TmEntry e : entries) {
                Map<String, Object> m = new LinkedHashMap<>();
                m.put("source", e.source);
                m.put("target", e.target);
                put(m, "changedBy", e.changedBy);
                if (e.changedAt != 0) {
                    m.put("changedAt", e.changedAt);
                }
                put(m, "id", e.id);
                put(m, "prev", e.prev);
                put(m, "next", e.next);
                put(m, "taggedSource", e.taggedSource);
                if (e.tags != null && !e.tags.isEmpty()) {
                    m.put("tags", new TreeMap<>(e.tags));
                }
                lines.add(m);
            }
        }
        counts.put(name, entries.size());
    }

    /** The text as it is, or a word gone, a word changed, or two changes. */
    private static String changed(String text, int how, int i) {
        List<String> w = new ArrayList<>(Arrays.asList(text.split(" ")));
        if (how == 0 || w.size() < 4) {
            return text;
        }
        int at = 1 + i % (w.size() - 2);
        if (how == 1) {
            w.remove(at);
        } else {
            w.set(at, "example");
        }
        if (how == 3) {
            w.add(1 + (i * 7) % (w.size() - 1), i % 10 + "");
        }
        return String.join(" ", w);
    }

    private void search(String name, FuzzyIndex index, List<String> texts) throws IOException {
        Scorer scorer = Scorer.of("en");
        int found = 0;
        try (Lines lines = new Lines(name)) {
            for (String t : texts) {
                Map<String, Object> m = new LinkedHashMap<>();
                m.put("text", t);
                List<Object> hits = new ArrayList<>();
                for (FuzzyIndex.Hit h : index.find(t, 20, 50, e -> true)) {
                    Map<String, Object> x = new LinkedHashMap<>();
                    x.put("score", h.score);
                    x.put("source", h.entry.source);
                    x.put("target", h.entry.target);
                    // the score worked out alone must be the same
                    if (scorer.score(t, h.entry.source) != h.score) {
                        x.put("scoreAlone", scorer.score(t, h.entry.source));
                    }
                    hits.add(x);
                }
                found += hits.isEmpty() ? 0 : 1;
                m.put("hits", hits);
                lines.add(m);
            }
        }
        counts.put(name, found + " of " + texts.size() + " texts have matches");
    }

    /** The translations in the Firefox and Godot samples as a TMX file. */
    private void interfaceTm(File file) throws IOException {
        Files.createDirectories(file.getParentFile().toPath());
        try (BufferedWriter w = Files.newBufferedWriter(file.toPath(), StandardCharsets.UTF_8)) {
            w.write("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tmx version=\"1.4\">\n<header creationtool=\"answer-key\""
                    + " creationtoolversion=\"1\" segtype=\"sentence\" o-tmf=\"none\" adminlang=\"en\" srclang=\"en\""
                    + " datatype=\"plaintext\"/>\n<body>\n");
            Set<String> seen = new HashSet<>();
            for (SegmentTable t : tables) {
                if (!t.document.startsWith("05") && !t.document.startsWith("06")) {
                    continue;
                }
                for (SegmentRow r : t.rows()) {
                    if (!r.isTranslated() || !xmlSafe(r.source) || !xmlSafe(r.translation)
                            || !seen.add(r.source + '\u0000' + r.translation)) {
                        continue;
                    }
                    w.write("<tu><tuv xml:lang=\"en\"><seg>" + escape(r.source) + "</seg></tuv><tuv xml:lang=\"es-AR\""
                            + "><seg>" + escape(r.translation) + "</seg></tuv></tu>\n");
                }
            }
            w.write("</body>\n</tmx>\n");
        }
    }

    private static boolean xmlSafe(String s) {
        return s.codePoints().allMatch(c -> c >= 0x20 || c == '\n' || c == '\t');
    }

    private static String escape(String s) {
        return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;");
    }

    /** The words of a text as the matching sees them. */
    private void words() throws Exception {
        List<String[]> texts = new ArrayList<>();
        List<TmEntry> entries = tico().entries();
        for (int i = 0; i < entries.size(); i += 15) {
            texts.add(new String[] { "en", entries.get(i).source });
            texts.add(new String[] { "es-AR", entries.get(i).target });
        }
        for (String line : Files.readAllLines(new File(tool, "sentences.tsv").toPath(), StandardCharsets.UTF_8)) {
            String[] c = line.split("\t", 2);
            if (c.length == 2 && !line.startsWith("#")) {
                texts.add(new String[] { c[0], c[1].replace("\\n", "\n") });
            }
        }
        Map<String, ITokenizer> byLanguage = new LinkedHashMap<>();
        Set<String> unknown = new java.util.TreeSet<>();
        try (Lines lines = new Lines("tm/words.jsonl")) {
            for (String[] t : texts) {
                ITokenizer tok = byLanguage.computeIfAbsent(t[0], Scorer::tokenizerFor);
                Map<String, Object> m = new LinkedHashMap<>();
                m.put("language", t[0]);
                m.put("text", t[1]);
                try {
                    m.put("words", tok.tokenizeWordsToStrings(t[1], ITokenizer.StemmingMode.NONE));
                    m.put("stems", tok.tokenizeWordsToStrings(t[1], ITokenizer.StemmingMode.MATCHING));
                    m.put("verbatim", tok.tokenizeVerbatimToStrings(t[1]));
                } catch (RuntimeException e) {
                    // the general tokenizer, which asks the open project for its language: none is open here
                    unknown.add(t[0]);
                    continue;
                }
                lines.add(m);
            }
        }
        Map<String, String> names = new LinkedHashMap<>();
        byLanguage.forEach((l, t) -> names.put(l, t.getClass().getSimpleName()));
        json("tm/tokenizers.json", names);
        counts.put("languagesWithoutWordList", unknown);
    }

    private void concordance() throws Exception {
        String[] queries = { "coronavirus", "public health", "\"public health\"", "health public", "test", "tests",
                "testing", "COVID-19", "covid 19", "infect", "infected people", "face mask", "masks", "hand washing",
                "wash your hands", "19 March", "Italy", "italy", "United States", "vaccin", "the", "of the", "fever",
                "salud", "salud p\u00FAblica", "salud publica", "pruebas", "lavarse las manos", "mascarilla",
                "Estados Unidos", "fallecimientos", "ni\u00F1os", "SARS-CoV-2", "respiratory", "R0", "50%", "zzz" };
        ITokenizer en = Scorer.tokenizerFor("en");
        ITokenizer es = Scorer.tokenizerFor("es-AR");
        List<TmEntry> entries = tico().entries();
        try (Lines lines = new Lines("tm/concordance.jsonl")) {
            for (String q : queries) {
                for (int how = 0; how < 4; how++) {
                    Concordance.Options o = new Concordance.Options();
                    o.query = q;
                    o.wholeWords = how != 1;
                    o.endings = how == 2;
                    o.matchCase = how == 3;
                    Concordance c = Concordance.searchAll(entries, o, en, es, null);
                    Map<String, Object> m = new LinkedHashMap<>();
                    m.put("query", q);
                    m.put("wholeWords", o.wholeWords);
                    m.put("endings", o.endings);
                    m.put("matchCase", o.matchCase);
                    m.put("total", c.total);
                    List<Object> hits = new ArrayList<>();
                    for (Concordance.Hit h : c.hits.subList(0, Math.min(50, c.hits.size()))) {
                        Map<String, Object> x = new LinkedHashMap<>();
                        x.put("source", h.source);
                        x.put("target", h.target);
                        x.put("side", h.side == null ? null : h.side.name());
                        x.put("found", h.found);
                        put(x, "guess", h.guessText());
                        hits.add(x);
                    }
                    m.put("hits", hits);
                    lines.add(m);
                }
            }
        }
        counts.put("tm/concordance.jsonl", queries.length * 4);
    }

    private void analysis(String name, FuzzyIndex index) throws IOException {
        Analysis.Report report = Analysis.analyse(tables, index);
        json(name, JSON.valueToTree(report));
    }

    // ------------------------------------------------------------------ QA

    /** QA on the translations that came in the samples, with the term list of this tool. */
    private void qaOfDocuments(RealProject p) throws Exception {
        File terms = new File(p.getProjectProperties().getGlossaryRoot(), "terms.tsv");
        Files.createDirectories(terms.getParentFile().toPath());
        Files.copy(new File(tool, "terms.tsv").toPath(), terms.toPath(), StandardCopyOption.REPLACE_EXISTING);
        QaJob.FilesOnlyGlossaries glossaries = new QaJob.FilesOnlyGlossaries(
                new File(p.getProjectProperties().getWriteableGlossary()));
        glossaries.loadAll(new File(p.getProjectProperties().getGlossaryRoot()));
        CoreState.getInstance().setGlossaryManager(glossaries);
        QaEngine engine = ProjectQa.engine();
        engine.profile().write(folderFile("qa/profile.json"));
        for (IProject.FileInfo fi : p.getProjectFiles()) {
            List<QaSegment> segments = new ArrayList<>();
            int translated = 0;
            for (SourceTextEntry ste : fi.entries) {
                String t = translationOf(p, ste);
                translated += t == null ? 0 : 1;
                segments.add(ProjectQa.segment(ste, t));
            }
            if (translated > 0) {
                findings("qa/" + fi.filePath.replace('\\', '/') + ".jsonl", engine.checkAll(segments), true);
            }
        }
    }

    /** Pairs of the TM with one fault each, so that every kind of check has something to find. */
    private void qaCases() throws Exception {
        List<TmEntry> entries = tico().entries();
        QaProfile profile = QaProfile.standard();
        for (QaCheck c : QaCheck.values()) {
            profile.set(c, true, c.defaultSeverity);
        }
        profile.forbiddenCharacters = "\u00A4\u2022";
        profile.forbiddenWords.add("gripe");
        profile.customRules.add(new QaProfile.CustomRule("Percent kept", "\\d+\\s*%", "\\d+\\s*%", true,
                org.omegat.core.qa.QaSeverity.WARNING));
        profile.write(folderFile("qa/cases-profile.json"));
        QaEngine engine = new QaEngine(profile, "es-AR");
        List<QaSegment> segments = new ArrayList<>();
        int n = 0;
        try (Lines lines = new Lines("qa/cases.jsonl")) {
            for (int i = 0; i < 1200; i++) {
                TmEntry e = entries.get(i * 2);
                int fault = i % 24;
                QaSegment s = new QaSegment("case-" + i, "cases", ++n, e.source, e.target);
                fault(s, fault, i > 0 ? entries.get(i * 2 - 2) : e);
                segments.add(s);
                Map<String, Object> m = new LinkedHashMap<>();
                m.put("n", s.number);
                m.put("fault", FAULTS[fault]);
                m.put("source", s.source);
                put(m, "translation", s.translation);
                if (!s.sourceTags.isEmpty()) {
                    m.put("sourceTags", s.sourceTags);
                }
                if (!s.targetTags.isEmpty()) {
                    m.put("targetTags", s.targetTags);
                }
                if (s.maxLength != null) {
                    m.put("maxLength", s.maxLength);
                }
                List<Object> terms = new ArrayList<>();
                for (QaSegment.Term t : s.terms) {
                    Map<String, Object> x = new LinkedHashMap<>();
                    x.put("source", t.source);
                    x.put("targets", t.targets);
                    x.put("used", t.used);
                    x.put("forbiddenUsed", t.forbiddenUsed);
                    terms.add(x);
                }
                if (!terms.isEmpty()) {
                    m.put("terms", terms);
                }
                lines.add(m);
            }
        }
        findings("qa/cases.findings.jsonl", engine.checkAll(segments), false);
    }

    private static final String[] FAULTS = { "none", "not translated", "same as the source", "space at the end",
            "two spaces", "forbidden character", "word twice", "damaged character", "digits changed", "placeholder lost",
            "address changed", "no end punctuation", "bracket open", "quote open", "space before the comma",
            "small first letter", "tag lost", "tag added", "tags in another order", "term not used", "forbidden term",
            "too long for the limit", "much too long", "translation of another text" };

    private static void fault(QaSegment s, int fault, TmEntry other) {
        String t = s.translation;
        int space = t.indexOf(' ', t.length() / 2);
        space = space < 0 ? t.length() : space;
        switch (fault) {
        case 1 -> s.translation = null;
        case 2 -> s.translation = s.source;
        case 3 -> s.translation = t + " ";
        case 4 -> s.translation = t.substring(0, space) + " " + t.substring(space);
        case 5 -> s.translation = t.substring(0, space) + " \u2022" + t.substring(space);
        case 6 -> s.translation = t.substring(0, space) + " casa casa" + t.substring(space);
        case 7 -> s.translation = t.replaceFirst("[\u00E1\u00E9\u00ED\u00F3\u00FA\u00F1]", "\u00C3\u00B3") + "\uFFFD";
        case 8 -> {
            s.source = s.source + " (24)";
            s.translation = t + " (42)";
        }
        case 9 -> {
            s.source = "%1$s: " + s.source + " {name}";
            s.translation = "%1$s: " + t;
        }
        case 10 -> {
            s.source = s.source + " https://example.org/a";
            s.translation = t + " https://example.org/b";
        }
        case 11 -> s.translation = t.replaceFirst("[.!?:]+$", "");
        case 12 -> s.translation = "(" + t;
        case 13 -> s.translation = "\"" + t;
        case 14 -> s.translation = t.substring(0, space) + " ," + t.substring(space);
        case 15 -> s.translation = t.isEmpty() ? t : t.substring(0, 1).toLowerCase(java.util.Locale.ROOT)
                + t.substring(1);
        case 16, 17, 18 -> {
            s.source = "<b0>" + s.source + "</b0> <x1/>";
            s.sourceTags = new ArrayList<>(List.of("<b0>", "</b0>", "<x1/>"));
            s.targetTags = new ArrayList<>(fault == 16 ? List.of("<b0>", "</b0>")
                    : fault == 17 ? List.of("<b0>", "</b0>", "<x1/>", "<x2/>") : List.of("<x1/>", "<b0>", "</b0>"));
            s.translation = fault == 16 ? "<b0>" + t + "</b0>"
                    : fault == 17 ? "<b0>" + t + "</b0> <x1/><x2/>" : "<x1/> <b0>" + t + "</b0>";
        }
        case 19 -> s.terms.add(new QaSegment.Term("health", List.of("salud"), false));
        case 20 -> s.terms.add(new QaSegment.Term("flu", List.of("influenza"), true, List.of("gripe")));
        case 21 -> s.maxLength = Math.max(1, t.length() - 5);
        case 22 -> s.translation = t + " " + t + " " + t;
        case 23 -> s.translation = other.target;
        default -> {
        }
        }
    }

    private void findings(String name, List<QaIssue> issues, boolean bySegment) throws IOException {
        Map<String, Integer> kinds = new TreeMap<>();
        try (Lines lines = new Lines(name)) {
            for (QaIssue i : issues) {
                Map<String, Object> m = new LinkedHashMap<>();
                m.put("n", i.number);
                m.put("check", i.check.name());
                m.put("severity", i.severity.name());
                m.put("message", i.message);
                put(m, "detail", i.detail);
                if (bySegment) {
                    m.put("source", i.source);
                    put(m, "translation", i.translation);
                }
                lines.add(m);
                kinds.merge(i.check.name(), 1, Integer::sum);
            }
        }
        counts.put(name, kinds);
    }

    // ------------------------------------------------------------------ writing

    private void about() throws IOException {
        Map<String, Object> m = new LinkedHashMap<>();
        m.put("version", VERSION);
        File jar = new File(Core.class.getProtectionDomain().getCodeSource().getLocation().getPath());
        m.put("program", org.omegat.util.OStrings.getVersion() + " " + org.omegat.util.OStrings.getSimpleVersion());
        m.put("programSha256", sha256(jar));
        m.put("java", Runtime.version().feature());
        m.put("mark", List.of(OPEN, CLOSE));
        m.put("counts", counts);
        json("about.json", m);
        try (Stream<Path> files = Files.walk(out.toPath())) {
            List<Path> all = files.filter(Files::isRegularFile).sorted(Comparator.comparing(Path::toString)).toList();
            System.out.println(all.size() + " files in " + out);
        }
    }

    private static void put(Map<String, Object> m, String name, String value) {
        if (value != null && !value.isEmpty()) {
            m.put(name, value);
        }
    }

    private void json(String name, Object value) throws IOException {
        // "\n" on every computer
        String text = JSON.writer(new com.fasterxml.jackson.core.util.DefaultPrettyPrinter()
                .withObjectIndenter(new com.fasterxml.jackson.core.util.DefaultIndenter("  ", "\n")))
                .writeValueAsString(value);
        Files.writeString(folderFile(name).toPath(), text + "\n", StandardCharsets.UTF_8);
    }

    private File folder(String name) throws IOException {
        File f = new File(out, name);
        Files.createDirectories(f.toPath());
        return f;
    }

    private File folderFile(String name) throws IOException {
        File f = new File(out, name);
        Files.createDirectories(f.getParentFile().toPath());
        return f;
    }

    private static File[] listed(File folder) {
        // "01-name": the samples of docs/SAMPLES.md; other files in that folder are Guido's own
        boolean numbered = folder.getName().equals("documents");
        File[] files = folder.listFiles(f -> f.isFile() && !f.getName().equals("desktop.ini")
                && (!numbered || f.getName().matches("\\d\\d-.*")));
        if (files == null) {
            throw new IllegalArgumentException(folder + " is not there.");
        }
        Arrays.sort(files, Comparator.comparing(File::getName));
        return files;
    }

    private static String sha256(File f) throws IOException {
        try {
            return HexFormat.of().formatHex(MessageDigest.getInstance("SHA-256").digest(Files.readAllBytes(f.toPath())));
        } catch (java.security.NoSuchAlgorithmException e) {
            throw new IllegalStateException(e);
        }
    }

    private static void say(String what) {
        System.out.println(what);
    }

    /** A file with one JSON object per line. */
    private final class Lines implements AutoCloseable {
        private final BufferedWriter w;

        Lines(String name) throws IOException {
            w = Files.newBufferedWriter(folderFile(name).toPath(), StandardCharsets.UTF_8);
        }

        void add(Object o) throws IOException {
            w.write(JSON.writeValueAsString(o));
            w.write('\n');
        }

        @Override
        public void close() throws IOException {
            w.close();
        }
    }
}
