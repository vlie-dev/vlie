//! verdict: javac 27.0.1.1 reject h=bce58ff99110b47e compiler.err.missing.ret.stmt@2:65
class T { String h(boolean b) { if (b) { return "a"; } else { } } }
                                                             // ^ J20003 empty-else-branch
