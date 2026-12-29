//! verdict: javac 25.0.5 reject h=3bca5f377d58f60b compiler.err.module.decl.sb.in.module-info.java@3:1 compiler.err.conflicting.opens@3:36
//! varies: the descriptor also opens a package twice
module com.app { opens p.q; opens p.q; }
                         // ^^^^^^^^^^ J25005 same-package-twice
//~^^ J25033 module-declaration-in-another-file
