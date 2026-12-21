//! tests: J06007 resolved-annotation-type
//! expect: none
//! verdict: javac 25.0.5 accept h=9d350b39dde27b77
class Anns {
    @interface Marker {}

    @Marker
    @Deprecated
    void m() {}
}
