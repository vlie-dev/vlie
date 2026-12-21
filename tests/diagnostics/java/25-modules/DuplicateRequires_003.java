//! verdict: javac 25.0.5 reject h=d52807280590f176 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.duplicate.requires@2:59
module x { requires transitive java.logging; requires java.logging; }
                                          // ^^^^^^^^^^^^^^^^^^^^^^ J25003 different-modifiers
//~^^ J25033 module-declaration-in-another-file
