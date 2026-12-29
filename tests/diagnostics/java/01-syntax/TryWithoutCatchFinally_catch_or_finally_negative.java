//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc02afcb64871928
class Foo {
    void caught() {
        try {} catch (Exception e) {}
    }
    void finished() {
        try {} finally {}
    }
}
