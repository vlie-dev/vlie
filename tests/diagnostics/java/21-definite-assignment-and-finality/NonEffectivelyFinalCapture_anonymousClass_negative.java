//! tests: J21007 inner-class-captures
//! expect: none
//! verdict: javac 27.0.1.1 accept h=548eb367e6556211
class Base {
    int inherited = 3;
}

class N {
    void use(int i) {}

    void effectivelyFinal() {
        int a = 1;
        final int b;
        b = 2;
        Runnable r = new Runnable() {
            public void run() { use(a + b); }
        };
    }

    void ownFieldShadows() {
        int f = 0;
        f = 1;
        Object o = new Object() {
            int f = 2;
            int g() { return f; }
        };
    }

    void inheritedFieldShadows() {
        int inherited = 0;
        inherited = 1;
        Base o = new Base() {
            int g() { return inherited; }
        };
    }

    void localOfItsOwn() {
        Runnable r = new Runnable() {
            public void run() { int c = 0; c = 1; use(c); }
        };
    }
}
