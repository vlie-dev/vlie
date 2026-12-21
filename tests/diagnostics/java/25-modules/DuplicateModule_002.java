//! verdict: javac 25.0.5 reject h=12a0732e4cbffc56 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.expected@2:16
module first {} module second {} module third {}
             // ^^^^^^^^^^^^^ J25015 two-declarations-in-one-file
