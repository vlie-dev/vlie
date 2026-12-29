//! tests: J05013 distinct-binary-names
//! expect: none
//! verdict: javac 27.0.1.1 accept h=24848b23cefe113b
class Catalog {
    static final class Shelf$Box {}
    static final class Shelf {
        static final class Crate {}
    }
    static final class Rack {
        static final class Box {}
    }
}
