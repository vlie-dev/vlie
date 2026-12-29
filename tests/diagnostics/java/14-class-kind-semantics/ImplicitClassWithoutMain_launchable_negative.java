//! tests: J14025 launchable-main-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d9320fc29c974a65
String greeting = "hello";

void main(String... args) {
    System.out.println(greeting);
}
