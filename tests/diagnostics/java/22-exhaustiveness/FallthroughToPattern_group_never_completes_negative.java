//! tests: J22009 group-that-cannot-complete
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ed80090abca74a53
class T {
    static final boolean FOREVER = true;

    void loop(Object o) {
        switch (o) {
            case String s:
                while (FOREVER) {
                    System.out.println(s);
                }
            case Integer x:
                break;
            default: break;
        }
    }

    int expression(Object o) {
        return switch (o) {
            case String s:
                yield 0;
            case Integer x:
                yield 1;
            default: yield 2;
        };
    }
}
