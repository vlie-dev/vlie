//! tests: J08001 cross-interface-generic-sam-override-equivalence
//! expect: none
//! verdict: javac 27.0.1.1 accept h=bdcb2b195a2030ba
interface I1<T> {
    void accept(T x);
}

interface I2 {
    void accept(String x);
}

interface ValidSam extends I1<String>, I2 {}

class Use {
    void test() {
        ValidSam ok = s -> {
            int n = s.length();
        };
    }
}
