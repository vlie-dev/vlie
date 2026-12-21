//! verdict: javac 25.0.5 reject h=1b9ad1990e945bd5 compiler.err.var.might.not.have.been.initialized@2:35
class T { int f() { int y; return y; } }
                               // ^ J21001 never-assigned
