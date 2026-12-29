//! varies: the descriptor also requires an unknown module
//! verdict: javac 27.0.1.1 reject h=c879a5ef0bb7bcf5 compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.err.module.not.found@3:34
module com.app { requires no.such.module; }
              // ^^^^^^^^^^^^^^^^^^^^^^^^ J25001 requires-unknown-module
//~^^ J25033 module-declaration-in-another-file
