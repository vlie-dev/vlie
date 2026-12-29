//! verdict: javac 27.0.1.1 reject h=936a715f8a1390b4 compiler.err.cant.resolve(-,kindname.class)@16:13
// A qualified anonymous creation of a local class in a named package sees
// package-private member types declared in the same package.
package p;

class Use {
    void f() {
        class O {
            class I {
                class N {}
            }
        }
        O o = new O();
        Object a = o.new I() {
            N member;
            Missing nope;
//          ^ J06007 qualified-anonymous-creation-signature
        };
    }
}
