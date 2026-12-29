//! verdict: javac 27.0.1.1 reject h=68062dbb05313ab0 compiler.err.illegal.underscore@2:22
class A { int x = 1_2_; }
               // ^^^^ J00014 trailing-underscore
