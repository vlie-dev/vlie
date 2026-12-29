//! verdict: javac 25.0.5 reject h=d52807280590f176 compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.err.duplicate.requires@3:59
//! varies: the two `requires` differ in their modifiers
module x { requires transitive java.logging; requires java.logging; }
                                          // ^^^^^^^^^^^^^^^^^^^^^^ J25003 different-modifiers
//~^^ J25033 module-declaration-in-another-file
