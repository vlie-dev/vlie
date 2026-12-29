//! tests: J01066 all-var
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc2a6f9aa6e18233
import java.util.function.*; class Foo { BiFunction<Integer,Integer,Integer> f = (var x, var y) -> x + y; }
