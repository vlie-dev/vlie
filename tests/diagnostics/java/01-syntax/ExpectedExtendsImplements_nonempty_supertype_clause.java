//! tests: J01011 nonempty-supertype-clause
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a316b772d609b361
interface Named extends Runnable {} abstract class Near implements Named {}
