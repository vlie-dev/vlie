//! verdict: javac 27.0.1.1 reject h=334cb0d46614d601 compiler.err.service.implementation.is.abstract@9:45
// ===== file: m/p/Service.java =====
package p; public interface Service {}
// ===== file: m/p/AbstractProvider.java =====
package p; public abstract class AbstractProvider implements Service {}
// ===== file: m/module-info.java =====
import p.Service;
import p.AbstractProvider;
module m { exports p; provides Service with AbstractProvider; }
//~^ J25010 implementation-is-abstract
