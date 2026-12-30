//! verdict: javac 27.0.1.1 reject h=828b1e4a153c4116 compiler.err.var.might.not.have.been.initialized@2:64
class T { int f(boolean b) { final int x; if (b) x = 1; return x; } }
                                                            // ^ J21001 assigned-on-one-branch
