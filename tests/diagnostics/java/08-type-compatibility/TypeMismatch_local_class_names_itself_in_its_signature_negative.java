//! tests: J08001 local-class-names-itself-in-its-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8880374b1e76a8a7
class Beans {
    void m() {
        {
            class C {
                public void setFoos(String[] foos) {}
            }
        }
        {
            class C {
                public C setFoos(String[] foos) {
                    return this;
                }

                C copy(C other) {
                    return other;
                }
            }
        }
    }
}
