//! tests: J21007 local-class-captures
//! expect: none
//! verdict: javac 27.0.1.1 accept h=3319714edab41858
class N {
    void use(int i) {}

    void m() {
        int a = 1;
        int f = 0;
        f = 1;
        class L {
            int f = 2;
            void run() { use(a); use(f); }
            int twice() { return helper() * 2; }
            int helper() { return a; }
        }
        new L().run();
    }
}
