//! tests: J06005 creator-local-variable-shadows-local-class-in-anonymous
//! expect: none
//! verdict: javac 27.0.1.1 accept h=082fda3aaf77f50d
class Base {
    Base() {}
}

class Host {
    static void test() {
        class V {
            int marker() { return 42; }
        }
        int V = 1;
        Base b = new Base() {
            int readValue(V inst) {
                int x = V;
                return x + inst.marker();
            }
        };
    }
}
