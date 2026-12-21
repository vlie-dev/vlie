//! tests: J02016 default-static-and-private-interface-bodies
//! expect: none
//! verdict: javac 25.0.5 accept h=b1e42f1ea68ce95e
interface I {
    default void d() { }
    static void s() { }
    private void p() { }
    void abstractOne();
}
