//! varies: the descriptor also exports a package twice
//! verdict: javac 27.0.1.1 reject h=d1219adbaef7a10c compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.err.conflicting.exports@3:40
module com.app { exports p.q; exports p.q; }
                           // ^^^^^^^^^^^^ J25004 same-package-twice
//~^^ J25033 module-declaration-in-another-file
