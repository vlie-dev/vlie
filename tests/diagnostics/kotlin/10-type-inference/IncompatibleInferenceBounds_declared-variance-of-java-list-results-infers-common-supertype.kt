//! verdict: kotlinc 2.4.20 accept h=890a1d8bcfe59854
//! tests: K10004 declared-variance-of-java-list-results-infers-common-supertype
//! expect: none
// ===== file: Animal.java =====
public class Animal {}
// ===== file: Cat.java =====
public class Cat extends Animal {}
// ===== file: Dog.java =====
public class Dog extends Animal {}
// ===== file: Shelter.java =====
import java.util.List;

public class Shelter {
    public static List<Cat> cats() { return null; }
    public static List<Dog> dogs() { return null; }
}
// ===== file: Use.kt =====
fun <X> either(first: List<X>, second: List<X>): X = first[0]

fun f() {
    val animal: Animal = either(Shelter.cats(), Shelter.dogs())
}
