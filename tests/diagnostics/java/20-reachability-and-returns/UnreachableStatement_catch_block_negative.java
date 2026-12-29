//! tests: J20001 catch-block
//! expect: none
//! verdict: javac 25.0.5 accept h=545fc50c2813eb4b
class T {
    void f() {
        try {} catch (RuntimeException e) { System.out.println(e); }
    }
}
