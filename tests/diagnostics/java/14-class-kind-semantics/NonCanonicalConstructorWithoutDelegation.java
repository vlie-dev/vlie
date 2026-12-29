//! verdict: javac 27.0.1.1 reject h=06521c4d23462bea compiler.err.non.canonical.constructor.invoke.another.constructor@3:12
record Point(int x, int y) {
    public Point(int x) {
//~^ J14026 non-canonical-constructor-without-this-call
        this.x = x;
        this.y = 0;
    }
}
