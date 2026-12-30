//! verdict: javac 27.0.1.1 reject h=2e2cd4b8779e4917 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.expected@2:30
module m { requires java.base }
//                           ^ J01001 module-directive
//~^^ J25033
