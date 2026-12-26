// SPDX-License-Identifier: GPL-3.0-or-later
package org.omegat.plugin.multilingual;
import java.io.*; import java.util.*;
public class Dump {
  static void put(PrintWriter w, String name, Map<String,String> m){ w.println("["+name+"]"); for (var e: new TreeMap<>(m).entrySet()) w.println(e.getKey()+"="+e.getValue()); }
  static void put(PrintWriter w, String name, String[][]... t){ w.println("["+name+"]"); for (var x:t) for (var r: x) w.println(r.length==3? r[0]+"-"+r[1]+"="+r[2] : r[0]+"="+r[1]); }
  static void words(PrintWriter w, String name, Collection<String> c){ w.println("["+name+"]"); w.println(String.join(" ", new TreeSet<>(c))); }
  public static void main(String[] a) throws Exception {
    try (PrintWriter w=new PrintWriter(a[0],"UTF-8")) {
      w.println("# Languages and countries, their codes and their names in seven languages, to know what a column holds.");
      w.println("# Made from OmegaQ's Java version (LanguageNames, HeaderLanguage). The names are those of the Unicode CLDR:");
      w.println("# Copyright (C) 1991-2025 Unicode, Inc. Unicode License V3.");
      put(w,"old",LanguageNames.OLD_CODES,LanguageNames.BIBLIOGRAPHIC); put(w,"windows",LanguageNames.WINDOWS);
      put(w,"country-for-language",LanguageNames.COUNTRY_FOR_LANGUAGE); put(w,"ambiguous",LanguageNames.AMBIGUOUS); put(w,"variants",LanguageNames.REGIONS);
      put(w,"three",LanguageNames.ISO_639_2);
      words(w,"scripts",LanguageNames.SCRIPTS); words(w,"words",LanguageNames.CODE_WORDS);
      words(w,"two",LanguageNames.ISO_639_1); words(w,"regions",LanguageNames.COUNTRIES);
      words(w,"locales",LanguageNames.LOCALES);
      var k=new TreeSet<String>(); for(char x='a';x<='z';x++)for(char y='a';y<='z';y++)for(char z='a';z<='z';z++){String c=""+x+y+z; if(HeaderLanguage.language(c,List.of(),true)!=null&&HeaderLanguage.language(c,List.of(),false)==null)k.add(c);}
      words(w,"known",k);
      put(w,"countries",HeaderLanguage.Index.COUNTRIES); put(w,"languages",HeaderLanguage.Index.LANGS);
    }
    var f=TextLanguage.class.getDeclaredField("SAMPLES"); f.setAccessible(true);
    try (PrintWriter w=new PrintWriter(a[1],"UTF-8")) { w.println("# What each language looks like, to know the language of a column. From OmegaQ's Java version (TextLanguage)."); for (String[] s:(String[][])f.get(null)) w.println(s[0]+"="+s[1]); }
  }
}
