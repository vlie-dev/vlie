//! tests: J11002 chained-call-over-lines
//! verdict: javac 27.0.1.1 reject h=6b67319d976a55ac compiler.err.cant.apply.symbols(-,kindname.method)@22:13 compiler.err.cant.apply.symbols(-,kindname.method)@25:18 compiler.err.cant.apply.symbols(-,kindname.method)@27:18
// javac reports a call no overload applies to at the `.` before the method it
// selects, so a call late in a chain is reported on its own line.
class Chain {
    Chain add(int a) {
        return this;
    }

    Chain add(boolean a) {
        return this;
    }

    Chain next(Object a) {
        return this;
    }

    void chained(Chain chain) {
        chain
            .next(
                this)
            .add("a") //~ J11002 chained-call-over-lines
            .add(1);
        chain.next(
            this).add("b"); //~ J11002
        chain.next(
            this). //~ J11002
            add("a");
        chain
            .add(1)
            .add(true);
    }
}
