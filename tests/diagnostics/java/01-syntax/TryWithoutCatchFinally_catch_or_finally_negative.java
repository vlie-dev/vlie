//! expect: none
//! verdict: javac 25.0.5 accept h=cc02afcb64871928
class Foo {
    void caught() {
        try {} catch (Exception e) {}
    }
    void finished() {
        try {} finally {}
    }
}
