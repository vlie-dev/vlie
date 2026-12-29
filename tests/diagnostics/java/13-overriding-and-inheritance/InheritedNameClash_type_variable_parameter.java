//! verdict: javac 27.0.1.1 reject h=1a5dad97102d305a compiler.err.name.clash.same.erasure.no.override@10:20 compiler.err.name.clash.same.erasure.no.override@21:14
class Shapes {
    static class Ordered implements Comparable<Ordered> {
        public int compareTo(Ordered other) {
            return 0;
        }
    }

    static class Reordered extends Ordered {
        public int compareTo(Object other) {
            //~^ J13023 type-variable-parameter
            return 1;
        }
    }

    static class Box<T> {
        void put(T value) {}
    }

    static class Objects extends Box<String> {
        void put(Object value) {}
        //~^ J13023 type-variable-parameter
    }
}
