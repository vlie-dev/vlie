//! tests: J10004 initializer-reads-the-variable
//! verdict: javac 27.0.1.1 reject h=d28f4e52edbb1d4b compiler.err.cant.infer.local.var.type(compiler.misc.local.self.ref,-)@9:13 compiler.err.var.might.not.have.been.initialized@9:26
class Counter {
    String echo(String s) {
        return s;
    }

    void count() {
        var total = echo(total);
//~^ J10004 initializer-reads-the-variable
//~^^ J21001
    }
}
