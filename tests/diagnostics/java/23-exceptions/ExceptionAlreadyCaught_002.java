//! verdict: javac 25.0.5 reject h=4c711defc6ac260f compiler.err.except.already.caught@3:71
class Base extends RuntimeException {} class Mid extends Base {} class Leaf extends Mid {}
class T { void work() {} void g() { try { work(); } catch (Base b) {} catch (Leaf l) {} } }
//~^ J23004 subclass-after-superclass
