//! tests: J07002 qualified-creation-of-a-static-member-sharing-an-inner-class-name
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a57a2b5300f701c1
// `new Directory.Cleanup(..)` creates the record nested in `Directory`, which
// is static (JLS 8.10), though the enclosing test class declares an inner
// class of the same simple name; junit's CloseablePathTests is the shape.
class Directory {
    record Cleanup(String mode) {
    }
}

class CloseablePathTests {
    class Cleanup {
    }

    static Directory.Cleanup cleanup(String mode) {
        return new Directory.Cleanup(mode);
    }
}
