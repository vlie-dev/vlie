//! from: protostuff/protostuff@1274351a protostuff-runtime-md/RuntimeFieldFactory.java
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0683e885e38ab212
// ===== file: library/runtime/RuntimeEnv.java =====
// MODULE: :library ->
package runtime;
public class RuntimeEnv {}
// ===== file: app/SyncProtostuff.java =====
// MODULE: :app -> :library
import runtime.RuntimeEnv;

class SyncProtostuff {
    RuntimeEnv context;
}
