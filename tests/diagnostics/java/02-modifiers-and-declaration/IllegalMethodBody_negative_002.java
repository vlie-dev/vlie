//! tests: J02016 default-static-and-private-interface-bodies
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b1e42f1ea68ce95e
interface I {
    default void d() { }
    static void s() { }
    private void p() { }
    void abstractOne();
}
