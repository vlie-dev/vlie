//! verdict: javac 25.0.5 reject h=75350777301bb71b compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.conflicting.exports@2:42
module m { exports a; exports b; exports a; }
                              // ^^^^^^^^^^ J25004 same-package-twice
//~^^ J25033 module-declaration-in-another-file
