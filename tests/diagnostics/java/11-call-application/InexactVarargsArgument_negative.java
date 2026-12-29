//! tests: J11008 exact-array-or-element
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a162a2e6ede139c9
class Log {
    void print(Object... values) {}

    void words(String... values) {}

    void run(Object[] all, String[] names) {
        print(all);
        print((Object) null);
        print((Object[]) null);
        print("one");
        print(names, names);
        print();
        words(names);
    }
}
