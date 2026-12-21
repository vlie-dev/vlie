//! from: redisson/redisson@16c4908a redisson-spring/redisson-spring-boot-starter
//! tests: J06007 type-in-unrelated-module
//! verdict: javac 25.0.5 reject h=f16906ff9a2f5433 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@18:30
// ===== file: hidden/redis/DataSourceAutoConfiguration.java =====
// MODULE: :hidden ->
package redis;
public class DataSourceAutoConfiguration {}
// ===== file: library/redis/RedisAutoConfiguration.java =====
// MODULE: :library ->
package redis;
public class RedisAutoConfiguration {}
// ===== file: app/SyncRedisson.java =====
// MODULE: :app -> :library
import redis.*;

class SyncRedisson {
    RedisAutoConfiguration config;
    Object unavailable = new DataSourceAutoConfiguration(); //~ J06007 type-in-unrelated-module
}
