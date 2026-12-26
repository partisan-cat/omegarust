// SPDX-License-Identifier: GPL-3.0-or-later
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import org.omegat.filters2.regex.CommonRegexRules;
import org.omegat.filters2.regex.RegexRule;
import org.omegat.filters2.regex.RegexTagger;
import org.omegat.filters2.regex.TagDetector;

import com.fasterxml.jackson.databind.ObjectMapper;

/**
 * What the Java version's ready-made tag rules find in texts, each alone; which rules its detector suggests; and what
 * those find one after the other. Arguments: the folder to write to, then the files: .txt (a text a line) or the
 * .jsonl of segments/.
 */
public final class TagKey {
    public static void main(String[] args) throws Exception {
        ObjectMapper json = new ObjectMapper();
        File out = new File(args[0]);
        Files.createDirectories(out.toPath());
        for (int a = 1; a < args.length; a++) {
            File f = new File(args[a]);
            List<String> texts = new ArrayList<>();
            for (String line : Files.readAllLines(f.toPath(), StandardCharsets.UTF_8)) {
                texts.add(f.getName().endsWith(".jsonl") ? json.readTree(line).get("source").asText() : line);
            }
            Map<String, Object> doc = new LinkedHashMap<>();
            List<Object> rules = new ArrayList<>();
            for (CommonRegexRules.Common c : CommonRegexRules.all()) {
                Map<String, List<String>> found = new LinkedHashMap<>();
                for (int i = 0; i < texts.size(); i++) {
                    List<String> here = new ArrayList<>();
                    Matcher m = Pattern.compile(c.pattern).matcher(texts.get(i));
                    while (m.find()) {
                        here.add(m.group());
                    }
                    if (!here.isEmpty()) {
                        found.put(String.valueOf(i), here);
                    }
                }
                Map<String, Object> r = new LinkedHashMap<>();
                r.put("name", c.name);
                r.put("found", found);
                rules.add(r);
            }
            TagDetector.Result res = TagDetector.detect(texts, List.of());
            List<RegexRule> suggested = new ArrayList<>();
            res.suggestions.forEach(s -> suggested.add(s.rule));
            Map<String, Object> marked = new LinkedHashMap<>();
            for (int i = 0; i < texts.size(); i++) {
                List<Object> here = new ArrayList<>();
                for (RegexTagger.Span s : RegexTagger.spans(texts.get(i), suggested)) {
                    here.add(List.of(s.rule, texts.get(i).substring(s.start, s.end)));
                }
                if (!here.isEmpty()) {
                    marked.put(String.valueOf(i), here);
                }
            }
            doc.put("texts", texts);
            doc.put("rules", rules);
            doc.put("suggestions", res.suggestions);
            doc.put("marked", marked);
            json.writeValue(new File(out, f.getName().replaceAll("\\.(txt|jsonl)$", "") + ".json"), doc);
        }
    }
}
