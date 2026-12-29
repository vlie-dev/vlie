//! verdict: javac 27.0.1.1 reject h=2b29f02290d769ce compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:42
// A member class of a body-local class resolves its generic supertype
// arguments in its own header scope rather than erasing to a raw supertype.
class Holder {
    void m() {
        class L {
            class B<T> {
                T get() {
                    return null;
                }
            }

            class C extends B<String> {}

            void use() {
                String ok = new C().get();
                Integer bad = new C().get();
//                            ^ J08001 local-class-body-member-class-argument
            }
        }
    }
}
