//! tests: J13016 hash-code-declared-or-no-equals-override
//! expect: none
//! xlint: overrides
//! verdict: javac 27.0.1.1 accept h=894d72ddd084de8e
class Both {
    public boolean equals(Object other) {
        return other == this;
    }

    public int hashCode() {
        return 0;
    }
}

class Overload {
    public boolean equals(Overload other) {
        return other == this;
    }
}

abstract class Declared {
    public abstract boolean equals(Object other);
}

record Pair(int left) {
    public boolean equals(Object other) {
        return false;
    }
}
