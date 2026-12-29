//! verdict: javac 27.0.1.1 reject h=2f52adc7a26d4d56 compiler.err.unreachable.stmt@9:17
class N {
    void use(int i) {}

    void m() {
        Runnable r = new Runnable() {
            public void run() {
                return;
                use(1);
//              ^^^^^^^ J20001 statement-after-return-in-anonymous-class
            }
        };
    }
}
