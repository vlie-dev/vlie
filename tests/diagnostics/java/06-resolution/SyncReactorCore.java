//! from: reactor/reactor-core@09817ca4 CallSiteSupplierFactory.java
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8b095b54f30b0847
// ===== file: library/helper/CallSite.java =====
// MODULE: :library ->
package helper;
public class CallSite {}
// ===== file: app/SyncReactorCore.java =====
// MODULE: :app -> :library
import helper.CallSite;

class SyncReactorCore {
    CallSite trace;
}
