//! tests: J09010 method-reference-searches-parameterized-type
//! expect: none
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=437340f40b3c774c
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.Function;
import java.util.function.Supplier;

// Condition: a parameterized first parameter gives the search its
// parameterization, a constructor reference infers its arguments and a
// static method is no member of a parameterization.
class Refs {
    Function<List<String>, Integer> size = List::size;
    Function<List<String>, Integer> qualified = java.util.List::size;
    Function<Map.Entry<String, String>, String> key = Map.Entry::getKey;
    Supplier<List<String>> made = ArrayList::new;
    Supplier<List<String>> of = List::of;
}
