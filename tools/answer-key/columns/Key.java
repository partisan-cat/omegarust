// SPDX-License-Identifier: GPL-3.0-or-later
package org.omegat.plugin.multilingual;
import java.io.*; import java.nio.file.*; import java.util.*;
import com.fasterxml.jackson.databind.*;
/** What the column guesser says of headers and tables: lines of JSON in, lines of JSON out. */
public class Key {
  public static void main(String[] a) throws Exception {
    var m=new ObjectMapper();
    try (var r=Files.newBufferedReader(Path.of(a[0])); var w=new PrintWriter(a[1],"UTF-8")) {
      for (String l=r.readLine(); l!=null; l=r.readLine()) {
        JsonNode n=m.readTree(l); var o=m.createObjectNode();
        var t=new ArrayList<String>(); n.path("targets").forEach(x->t.add(x.asText()));
        String src=n.path("source").asText("");
        if (n.has("header")) { o.setAll((com.fasterxml.jackson.databind.node.ObjectNode)n); o.put("language", FilterSettings.guessLanguage(n.get("header").asText(), t)); }
        else {
          var rows=new ArrayList<List<String>>();
          if (n.has("rows")) n.get("rows").forEach(x->{var c=new ArrayList<String>(); x.forEach(y->c.add(y.asText())); rows.add(c);});
          var g=ColumnGuesser.guess(rows, src, t); o.setAll((com.fasterxml.jackson.databind.node.ObjectNode)n);
          o.put("first", g.firstRowHeader); var c=o.putArray("columns"); for (var x: g.columns) c.add(x.role.code+(x.language.isEmpty()?"":":"+x.language));
        }
        w.println(m.writeValueAsString(o));
      }
    }
  }
}
