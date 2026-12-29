//! verdict: javac 27.0.1.1 reject h=495089e2fa3d430b compiler.err.report.access@7:36
// ===== file: Lib.java =====
package p;
public class Lib { private interface Secret { int VALUE = 7; } }
// ===== file: Client.java =====
package p;
class Client { int g() { return Lib.Secret.VALUE; } }
                             // ^^^^^^^^^^ J04004 private-nested-interface
