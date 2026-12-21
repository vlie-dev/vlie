//! verdict: javac 25.0.5 reject h=373b788576b469aa compiler.err.except.already.caught@3:70
class Err extends RuntimeException {} class IoErr extends Err {} class NetErr extends IoErr {}
class T { void work() {} void h() { try { work(); } catch (Err e) {} catch (NetErr n) {} } }
//~^ J23004 subclass-after-superclass
