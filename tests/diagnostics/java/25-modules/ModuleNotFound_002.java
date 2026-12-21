//! verdict: javac 25.0.5 reject h=727ff7901cd005d1 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.module.not.found@2:48
module m { requires java.base; requires totally.absent; }
                            // ^^^^^^^^^^^^^^^^^^^^^^^^ J25001 requires-unknown-module
//~^^ J25033 module-declaration-in-another-file
