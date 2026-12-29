//! verdict: javac 27.0.1.1 reject h=72c44102cd3cd1da compiler.err.initializer.must.be.able.to.complete.normally@5:13 compiler.err.ret.outside.meth@6:17
class Foo {
    void f() {
        Object o = new Object() {
            {
                return;
//              ^^^^^^^ J19006 return-in-anonymous-class-initializer
//~^^^ J20002 return-in-initializer
            }
        };
    }
}
