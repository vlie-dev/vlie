//! verdict: javac 25.0.5 reject h=d35206448c0ff2a0 compiler.err.repeated.interface@2:56
interface A {} interface B {} class C implements A, B, A {}
                                                    // ^ J13003 non-adjacent-repeat
