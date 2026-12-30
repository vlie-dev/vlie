//! verdict: javac 27.0.1.1 reject h=9952ae42532cb637 compiler.err.duplicate.class@3:1
class Widget {}
class Widget {}
//~^ J05002 two-top-level-types
