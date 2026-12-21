//! verdict: javac 25.0.5 reject h=906b605847c742bd compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.invalid.module.directive@2:15
module test { bogus some.module; }
           // ^^^^^ J01020 unknown-directive
//~^^ J25033
