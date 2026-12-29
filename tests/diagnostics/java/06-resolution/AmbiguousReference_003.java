//! verdict: javac 27.0.1.1 reject h=ea63c4381140d032 compiler.err.ref.ambiguous@2:148
interface P { int shared = 0; } interface Q { int shared = 0; } interface R { int shared = 0; } class Impl implements P, Q, R { int use() { return shared; } }
                                                                                                                                                // ^^^^^^ J06003 field-from-three-interfaces
