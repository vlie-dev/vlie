//! tests: J01103 anonymous-class-method-without-result-type
//! verdict: javac 27.0.1.1 reject h=4ba109ecc64d3965 compiler.err.invalid.meth.decl.ret.type.req@5:9
class Tasks {
    Runnable task = new Runnable() {
        go() {}
//      ^^ J01103 anonymous-class-method-without-result-type

        public void run() {}
    };
}
