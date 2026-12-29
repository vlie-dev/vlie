//! tests: J06007 resolved-annotation-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9d350b39dde27b77
class Anns {
    @interface Marker {}

    @Marker
    @Deprecated
    void m() {}
}
