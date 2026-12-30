//! verdict: javac 27.0.1.1 reject h=806b2600b9fa6c0e compiler.err.unreachable.stmt@7:9
class N {
    static void use(int i) {}

    static {
        while (true) { }
        use(1);
//      ^^^^^^^ J20001 statement-after-loop-in-static-initializer
    }
}
