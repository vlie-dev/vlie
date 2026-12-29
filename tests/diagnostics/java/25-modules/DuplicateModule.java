//! verdict: javac 25.0.5 reject h=13bf06b110881f2d compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.expected@2:12
module a {} module b {}
         // ^^^^^^^^ J25015 two-declarations-in-one-file
//~^^ J25033 module-declaration-without-package
