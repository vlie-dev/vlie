//! verdict: javac 25.0.5 reject h=5246dc249ad4ade9 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.conflicting.opens@2:36
module m { opens a; opens b; opens a; }
                          // ^^^^^^^^ J25005 same-package-twice
//~^^ J25033 module-declaration-in-another-file
