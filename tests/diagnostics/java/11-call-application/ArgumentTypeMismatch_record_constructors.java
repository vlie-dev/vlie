//! verdict: javac 27.0.1.1 reject h=7634ce274faef82f compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@8:25 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:21 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:22 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@11:27 compiler.err.cant.apply.diamond.1(compiler.misc.diamond,-)@12:9
record Box<T>(T value) {}
record Compact(int x) { Compact {} }
record Explicit(int x) { Explicit(int x) { this.x = x; } }
class Use {
    void calls() {
        record Local<T>(T value) { Local {} }
        new Box<String>(1); //~ J11003 record-argument
        new Compact(false); //~ J11003 record-argument
        new Explicit(false); //~ J11003 record-argument
        new Local<String>(1); //~ J11003 record-argument
        new Box<>(1, 2); //~ J10001
    }
}
