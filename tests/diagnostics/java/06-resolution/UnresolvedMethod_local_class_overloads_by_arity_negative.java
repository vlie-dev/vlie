//! tests: J06005 local-class-overloads-by-arity
//! expect: none
//! verdict: javac 27.0.1.1 accept h=541299bbbea99a9c
// A local and an anonymous class overload one method name by its number of
// parameters, and each call finds the overload of its arity.
class Overloads {
    String local(String s) {
        class Sink {
            String last;
            void put(String x) { last = x; }
            void put(String x, int times) { last = x.repeat(times); }
        }
        Sink sink = new Sink();
        sink.put(s);
        sink.put(s, 2);
        return sink.last;
    }

    int anonymous(int n) {
        return new Object() {
            int add(int a) { return a; }
            int add(int a, int b) { return a + b; }
        }.add(n, 1);
    }
}
