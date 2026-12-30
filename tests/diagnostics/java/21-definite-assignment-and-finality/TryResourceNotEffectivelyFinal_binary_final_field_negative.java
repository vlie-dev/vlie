//! expect: none
//! tests: J21010 binary-final-field-resource
//! verdict: javac 27.0.1.1 accept h=ae2b78c7e5a2ded8
class Streams {
    void print() {
        try (System.out) {
            System.out.println();
        }
    }
}
