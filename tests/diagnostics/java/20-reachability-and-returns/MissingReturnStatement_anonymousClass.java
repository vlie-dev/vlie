//! verdict: javac 27.0.1.1 reject h=a76c854a772c99c5 compiler.err.missing.ret.stmt@9:13
class N {
    interface Size { int get(boolean c); }

    void m() {
        Size s = new Size() {
            public int get(boolean c) {
                if (c) return 1;
            }
//          ^ J20003 anonymous-class-method-falls-off
        };
    }
}
