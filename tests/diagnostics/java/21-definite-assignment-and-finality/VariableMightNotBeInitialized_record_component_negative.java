//! tests: J21001 record-component-assigned
//! expect: none
//! verdict: javac 27.0.1.1 accept h=64fcc866493ec795
record Range(int low, int high) {
    Range(int low, int high) {
        if (low > high) {
            throw new IllegalArgumentException();
        }
        this.low = low;
        this.high = this.low + high;
    }

    Range(int high) {
        this(0, high);
    }
}

record Name(String text) {
    Name {
        text = text.trim();
        int length = text.length();
    }
}

record Point(int x) {}
