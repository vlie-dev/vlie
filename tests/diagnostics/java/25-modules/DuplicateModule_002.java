//! verdict: javac 27.0.1.1 reject h=d3d953ea3d68f584 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.expected@2:20
module first.one {} module second {} module third.two {}
//                  ^^^^^^^^^^^^^ J25015 two-declarations-in-one-file
//~^^ J25033 module-declaration-without-package
