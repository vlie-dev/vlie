//! tests: J11001 local-class-super-call-finds-a-constructor
//! expect: none
//! verdict: javac 27.0.1.1 accept h=56824777ebd82cfb
// A local class's constructors call the constructors of the superclass its
// `extends` clause names: a generic class's with its argument, a sibling
// local class's, an inner class's, a variable-arity one, the JDK's, and the
// default ones of classes that declare none. A local interface, enum and
// record have no default constructor of their own to check.
class LocalSupers<C> {
    class Inner {
        Inner() { }
    }

    static class Gen<T> {
        Gen(T t) { }

        Gen() { }
    }

    static class Two {
        Two(int a) { }

        Two(String s, Object... rest) { }
    }

    <T extends Number> void m(T seed) {
        class A extends Gen<String> {
            A() { super("x"); }
        }
        class B extends A {
        }
        class D extends Inner {
        }
        class E extends Gen<T> {
            E(T t) { super(t); }
        }
        class F extends Two {
            F() { super(1); }

            F(String s) { super(s, 1, 2); }
        }
        class G extends java.util.ArrayList<String> {
        }
        class H<X> extends Gen<X> {
            H(X x) { super(x); }
        }
        class I extends Thread {
            I() { super("name"); }
        }
        interface J { }
        enum K { ONE }
        record R(int x) { }
        class Plain {
        }
        Runnable r = new Runnable() {
            class Deep extends Gen<C> {
            }

            public void run() { }
        };
    }
}
