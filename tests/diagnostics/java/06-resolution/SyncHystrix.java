//! from: Netflix/Hystrix@5ce3bc58 hystrix-javanica/BasicCacheTest.java
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8a44214df795456a
// ===== file: library/cache/CacheKey.java =====
// MODULE: :library ->
package cache;
public class CacheKey {}
// ===== file: app/SyncHystrix.java =====
// MODULE: :app -> :library
import cache.CacheKey;

class SyncHystrix {
    CacheKey key;
}
