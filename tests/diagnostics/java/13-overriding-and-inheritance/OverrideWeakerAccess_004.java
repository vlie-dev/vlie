//! verdict: javac 25.0.5 reject h=138fa6a0ae91f009 compiler.err.override.weaker.access(compiler.misc.cant.implement,-)@2:55
interface I { void m(); } class C implements I { void m() {} }
                                                   // ^ J13005 implicitly-public-interface-method
