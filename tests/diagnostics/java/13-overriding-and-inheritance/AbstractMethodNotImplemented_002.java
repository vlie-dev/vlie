//! verdict: javac 27.0.1.1 reject h=4808396457fc9692 compiler.err.does.not.override.abstract@2:29
interface I { void run(); } class C implements I {}
                         // ^^^^^^^ J13008 interface-method
