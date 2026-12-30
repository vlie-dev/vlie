//! tests: J20001 catch-block
//! expect: none
//! verdict: javac 27.0.1.1 accept h=545fc50c2813eb4b
class T {
    void f() {
        try {} catch (RuntimeException e) { System.out.println(e); }
    }
}
