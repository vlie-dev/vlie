//! verdict: javac 25.0.5 reject h=dc2a939affde57f5 compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.warn.module.not.found@3:31 compiler.err.conflicting.exports@3:46 compiler.warn.module.not.found@3:54
//! varies: one package exported to different target modules
module x { exports com.foo to m1; exports com.foo to m2; }
                               // ^^^^^^^^^^^^^^^^^^^^^^ J25004 qualified-to-different-targets
//~^^ J25033 module-declaration-in-another-file
//~^^^ J25034
//~^^^^ J25034
