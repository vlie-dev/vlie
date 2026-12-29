//! tests: J21010 effectively-final-resource-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6053f8cfa0aa6c9d
class T {
    void m() {
        R ac = new R();
        try (ac) {
            System.out.println(ac);
        }
    }
}
class R implements AutoCloseable {
    @Override
    public void close() {
    }
}
