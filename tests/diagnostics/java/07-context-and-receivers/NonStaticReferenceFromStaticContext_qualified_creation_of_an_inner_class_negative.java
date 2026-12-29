//! tests: J07001 qualified-creation-of-an-inner-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b1fdc9ffcf4ea214
// A qualified creation names its class as a member of the qualifier's type,
// whose value is the enclosing instance (JLS 15.9.1), so `UpdateTask`, an
// inner class of the generic `Cache`, is no simple name looked up across the
// static `Policy`, as caffeine's `cache.new UpdateTask(...)` in
// `BoundedLocalCache.BoundedPolicy` isn't.
abstract class Cache<K> {
    final class UpdateTask implements Runnable {
        UpdateTask(K key, int weight) {}

        @Override
        public void run() {}
    }

    void afterWrite(Runnable task) {}

    static final class Policy<K> {
        final Cache<K> cache;

        Policy(Cache<K> cache) {
            this.cache = cache;
        }

        void set(K key) {
            cache.afterWrite(cache.new UpdateTask(key, 0));
        }

        final class Expiration {
            void set(K key) {
                cache.afterWrite(cache.new UpdateTask(key, 0));
            }
        }
    }
}
