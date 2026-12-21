//! verdict: javac 25.0.5 reject h=d430c604f4615b48 compiler.err.var.might.not.have.been.initialized@2:89
class T { int f(boolean b) { int z; if (b) { z = 1; } else { z = 2; } int w; return z + w; } }
                                                                                     // ^ J21001 never-assigned
