//! expect: none
//! verdict: javac 27.0.1.1 accept h=451b76d0fa217957
sealed class Vehicle permits Car, Truck {}
final class Car extends Vehicle {}
non-sealed class Truck extends Vehicle {}
