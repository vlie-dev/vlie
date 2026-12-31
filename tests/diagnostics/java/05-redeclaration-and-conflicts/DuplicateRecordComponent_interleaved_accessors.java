//! verdict: javac 27.0.1.1 reject h=a48fe0496736bb2c compiler.err.already.defined(-,kindname.method)@2:20 compiler.err.already.defined(-,kindname.record.component)@2:32 compiler.err.already.defined(-,kindname.record.component)@2:40 compiler.err.already.defined(-,kindname.record.component)@2:48
record Pair(int x, long y, int x, long y, long y) {
//                 ^ J05014 interleaved-accessors
//                             ^ J05014 interleaved-accessors
//                                     ^ J05014 interleaved-accessors
//                                             ^ J05014 interleaved-accessors
    public int x() { return 0; }
}
