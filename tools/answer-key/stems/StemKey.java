// SPDX-License-Identifier: GPL-3.0-or-later
import java.io.PrintWriter;
import java.io.StringReader;
import java.nio.file.Files;
import java.nio.file.Paths;

import org.apache.lucene.analysis.Analyzer;
import org.apache.lucene.analysis.TokenStream;
import org.apache.lucene.analysis.en.EnglishAnalyzer;
import org.apache.lucene.analysis.es.SpanishAnalyzer;
import org.apache.lucene.analysis.tokenattributes.CharTermAttribute;
import org.apache.lucene.analysis.tokenattributes.OffsetAttribute;

/**
 * Writes the words by which Lucene compares each line of a text file, as the Java version does. Each line of the result:
 * the text, U+0003, and then its words, parted by U+0001; each word: what it is compared by, U+0002, and as it is written.
 *
 * <p>java -cp lucene-analyzers-common.jar;lucene-core.jar StemKey.java en texts.txt stems-en.txt
 */
public class StemKey {
    public static void main(String[] args) throws Exception {
        Analyzer analyzer = args[0].equals("en") ? new EnglishAnalyzer() : new SpanishAnalyzer();
        try (PrintWriter out = new PrintWriter(args[2], "UTF-8")) {
            for (String line : Files.readAllLines(Paths.get(args[1]))) {
                StringBuilder words = new StringBuilder();
                try (TokenStream stream = analyzer.tokenStream("", new StringReader(line))) {
                    CharTermAttribute term = stream.addAttribute(CharTermAttribute.class);
                    OffsetAttribute place = stream.addAttribute(OffsetAttribute.class);
                    stream.reset();
                    while (stream.incrementToken()) {
                        if (words.length() > 0) {
                            words.append('\u0001');
                        }
                        words.append(term).append('\u0002').append(line, place.startOffset(), place.endOffset());
                    }
                    stream.end();
                }
                out.println(line + '\u0003' + words);
            }
        }
    }
}
