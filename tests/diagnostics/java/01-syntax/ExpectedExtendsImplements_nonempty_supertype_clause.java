//! tests: J01011 nonempty-supertype-clause
//! expect: none
//! verdict: javac 25.0.5 accept h=a316b772d609b361
interface Named extends Runnable {} abstract class Near implements Named {}
