//! verdict: javac 25.0.5 reject h=e8adaeba9f54acce compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.duplicate.requires@2:63
module m { requires java.sql; requires java.xml; requires java.sql; }
                                              // ^^^^^^^^^^^^^^^^^^ J25003 same-module-twice
//~^^ J25033 module-declaration-in-another-file
