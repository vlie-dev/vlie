//! tests: J05013 distinct-binary-names
//! expect: none
//! verdict: javac 25.0.5 accept h=24848b23cefe113b
class Catalog {
    static final class Shelf$Box {}
    static final class Shelf {
        static final class Crate {}
    }
    static final class Rack {
        static final class Box {}
    }
}
