//! tests: J06004 name-in-scope
//! expect: none
//! varies: a local class inherits from a local class of the same block
//! verdict: javac 27.0.1.1 accept h=7af7e48ad154657e
class Host {
    void m() {
        class Base {
            int value = 1;

            int get() {
                return value;
            }
        }
        class Sub extends Base {
            int read() {
                return get() + value;
            }
        }
    }
}
