//! tests: J22009 unnamed-patterns-fall-through
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3a2848143aaad63f
class T {
    void a(Object o) {
        switch (o) {
            case String _:
            case Integer _:
                break;
            case Long l:
                System.out.println(l);
                break;
            default: break;
        }
    }
}
