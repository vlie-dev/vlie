//! tests: J24009 single-invocation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c58ff03786021aaa
class Once {
    Once(int n) {}

    Once() {
        this(1);
    }

    Once(String s) {
        super();
        System.out.println(s);
    }
}
