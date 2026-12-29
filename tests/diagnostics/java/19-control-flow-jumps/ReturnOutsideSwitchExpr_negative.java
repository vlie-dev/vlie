//! tests: J19008 return-in-nested-body
//! expect: none
//! verdict: javac 27.0.1.1 accept h=651bf4dc78b341be
class Foo {
    int f(int x) {
        return switch (x) {
            case 0 -> {
                Runnable r = () -> { return; };
                class Local { int m() { return 1; } }
                yield new Local().m();
            }
            default -> 0;
        };
    }
}
