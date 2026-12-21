//! verdict: javac 25.0.5 reject h=f4b42837595b2bbc compiler.err.repeated.interface@2:38
interface R {} class C implements R, R {}
                                  // ^ J13003 class-implements-twice
