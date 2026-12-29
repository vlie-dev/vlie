//! verdict: javac 27.0.1.1 reject h=638a422108efbe7c compiler.err.unreachable.stmt@8:13
class N {
    void use(int i) {}

    void m() {
        Runnable r = () -> {
            return;
            use(1);
//          ^^^^^^^ J20001 statement-after-return-in-lambda
        };
    }
}
