//! tests: J10003 capture-inside-its-own-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=073c4fe3283c58db
// Inside `Counts<K>` itself, the capture of `Counts<? extends K>` is bounded
// by the class's own type variable `K`, which is no self-reference of the
// capture: `put(map.getKey(i), ..)` takes the capture as a `K`, and its
// inference ends (REQ-5804). guava's `ObjectCountHashMap` copy constructor
// is the shape.
class Counts<K> {
    Counts(Counts<? extends K> map) {
        for (int i = map.first(); i != -1; i = map.next(i)) {
            put(map.getKey(i), map.getValue(i));
        }
    }

    int first() {
        return 0;
    }

    int next(int i) {
        return -1;
    }

    K getKey(int i) {
        return null;
    }

    int getValue(int i) {
        return 0;
    }

    int put(K key, int value) {
        return value;
    }
}
