//! tests: J14015 listed-direct-subclass
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b6e05cd1ef0872cd
class Outer {
    void run() {
        class Local {
            sealed interface Shape permits Circle {}
            enum Circle implements Shape {}
        }
    }
}
