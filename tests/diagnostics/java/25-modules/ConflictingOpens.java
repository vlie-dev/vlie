//! varies: the descriptor also opens a package twice
//! verdict: javac 27.0.1.1 reject h=3bca5f377d58f60b compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.err.conflicting.opens@3:36
module com.app { opens p.q; opens p.q; }
                         // ^^^^^^^^^^ J25005 same-package-twice
//~^^ J25033 module-declaration-in-another-file
