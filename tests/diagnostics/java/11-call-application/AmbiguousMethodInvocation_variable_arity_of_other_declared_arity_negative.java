//! tests: J11006 variable-arity-of-other-declared-arity
//! expect: none
//! from: jetty ArrayByteBufferPoolTest
//! verdict: javac 27.0.1.1 accept h=bc165183e2eda3ad
class Pool {
    Pool(int capacity) {}

    static class WithBucketCapacities extends Pool {
        WithBucketCapacities(int... capacities) {
            this(0L, 0L, capacities);
        }

        WithBucketCapacities(long maxHeap, long maxDirect, int... capacities) {
            super(capacities.length);
        }
    }

    static void sizes(int... capacities) {}

    static void sizes(long maxHeap, long maxDirect, int... capacities) {}

    void use() {
        Pool two = new WithBucketCapacities(1024, 65536);
        Pool three = new WithBucketCapacities(30, 24, 48);
        sizes(1, 2);
        sizes(1, 2, 3);
    }
}
