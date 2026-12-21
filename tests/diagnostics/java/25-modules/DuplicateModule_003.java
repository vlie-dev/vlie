//! verdict: javac 25.0.5 reject h=8b692e35ab10f2d3 compiler.err.module.decl.sb.in.module-info.java@2:1 compiler.err.expected@2:19
module only.one {} module dup.two {}
                // ^^^^^^^^^^ J25015 two-declarations-in-one-file
