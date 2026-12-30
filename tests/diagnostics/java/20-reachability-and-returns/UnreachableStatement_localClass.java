//! verdict: javac 27.0.1.1 reject h=ca84558e6406eb62 compiler.err.unreachable.stmt@9:17
class N {
    void use(int i) {}

    void m() {
        class L {
            void run() {
                return;
                use(1);
//              ^^^^^^^ J20001 statement-after-return-in-local-class
            }
        }
    }
}
