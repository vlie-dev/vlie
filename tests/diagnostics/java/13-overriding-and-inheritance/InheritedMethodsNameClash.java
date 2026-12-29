//! verdict: javac 27.0.1.1 reject h=239564494a818b4b compiler.err.name.clash.same.erasure.no.override.1@12:21
class Shapes {
    interface Sink<X> {
        void put(X value);
    }

    class Base {
        void put(Object value) {}
    }

    class Ints extends Base implements Sink<Integer> {
        public void put(Integer value) {}
        //~^ J13024 override-meets-another-erasure
    }
}
