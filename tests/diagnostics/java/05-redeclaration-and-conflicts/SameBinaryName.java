//! tests: J05013 member-type-with-a-taken-binary-name
//! verdict: javac 27.0.1.1 reject h=34d49b325b43f18a compiler.err.same.binary.name@6:22
class Catalog {
    static final class Shelf$Box {}
    static final class Shelf {
        static final class Box {}
//~^ J05013 member-type-with-a-taken-binary-name
    }
}
