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
