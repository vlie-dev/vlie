//! verdict: javac 27.0.1.1 reject h=f336bc16a8053727 compiler.err.cant.apply.symbols(-,kindname.constructor)@8:9 compiler.err.cant.apply.symbols(-,kindname.method)@9:12 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:18
record Choice(int x) {
    Choice(int x) { this.x = x; }
    Choice(String s) { this(s.length()); }
}
class Use {
    void calls(int[] arr) throws InterruptedException {
        new Choice(false); //~ J11002 record-overloads
        arr.wait(1, 2, 3); //~ J11002 object-overloads
        arr.wait("bad"); //~ J11003 object-wait-argument
    }
}
