//! tests: J54003 not-long-hash
//! expect: none
//! enable: J54003
//! verdict: javac 27.0.1.1 accept h=a31a6bea6900403a
class ManualPrimitiveHashCode_negative {
    int signedShift(long v) {
        // A signed shift differs from Long.hashCode for negative values.
        return (int) (v ^ (v >> 32));
    }

    int otherOperand(long v, long w) {
        return (int) (v ^ (w >>> 32));
    }

    int otherShift(long v) {
        return (int) (v ^ (v >>> 31));
    }

    int narrow(int i) {
        return (int) (i ^ (i >>> 16));
    }

    long widened(long v) {
        return (long) (v ^ (v >>> 32));
    }

    int sum(long v) {
        return (int) (v + (v >>> 32));
    }

    int call(long v) {
        return Long.hashCode(v);
    }

    int effect(long[] values, int i) {
        // Two reads of an expression with a side effect are not one value.
        return (int) (values[i++] ^ (values[i++] >>> 32));
    }
}
