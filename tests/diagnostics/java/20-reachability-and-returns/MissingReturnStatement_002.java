//! verdict: javac 27.0.1.1 reject h=c80075279bc13dc1 compiler.err.missing.ret.stmt@2:41
class T { int g(int x) { int y = x + 1; } }
                                     // ^ J20003 no-return
