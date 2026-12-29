//! varies: the descriptor also requires a module twice
//! verdict: javac 27.0.1.1 reject h=b60f0d0458c3c124 compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.err.duplicate.requires@3:51
module com.app { requires java.base; requires java.base; }
                                  // ^^^^^^^^^^^^^^^^^^^ J25003 same-module-twice
//~^^ J25033 module-declaration-in-another-file
