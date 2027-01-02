//! tests: J13006 local-method
//! tests: J13006 anonymous-method
//! tests: J13006 enum-constant-method
//! verdict: javac 27.0.1.1 reject h=043bd910795a0597 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.implement,-)@12:25 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.implement,-)@16:25 compiler.err.override.meth.doesnt.throw(compiler.misc.cant.override,-)@23:14
interface Contract {
    void run() throws InterruptedException;
}
class BodyClasses {
    void f() {
        class Local implements Contract {
            public void run(int n) throws Exception {}
            public void run() throws Exception {}
//~^ J13006 local-method
        }
        Contract other = new Contract() {
            public void run() throws Exception {}
//~^ J13006 anonymous-method
        };
    }
}
enum ConstantBody {
    VALUE {
        void run() throws Exception {}
//~^ J13006 enum-constant-method
    };
    abstract void run() throws InterruptedException;
}
