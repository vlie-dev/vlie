//! tests: J22008 non-constant-guard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6f5609dd35ed28e3
class T {
    boolean off = false;
    void a(Object o) {
        switch (o) {
            case String s when off -> {}
            case Integer i when true -> {}
            default -> {}
        }
    }
}
