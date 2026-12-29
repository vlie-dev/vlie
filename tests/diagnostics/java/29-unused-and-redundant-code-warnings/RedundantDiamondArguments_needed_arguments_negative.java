//! tests: J29003 needed-arguments
//! expect: none
//! xlint: -XDfind=diamond
//! verdict: javac 27.0.1.1 accept h=d37d6e43598bd045
import java.util.ArrayList;

class Lists<X> {
    Lists<?> wildcard = new Lists<String>();
    Object untyped = new Lists<String>();
    ArrayList<Integer> diamond = new ArrayList<>();
}
