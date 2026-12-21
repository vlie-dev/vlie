//! tests: J14025 launchable-main-method
//! expect: none
//! verdict: javac 25.0.5 accept h=d9320fc29c974a65
String greeting = "hello";

void main(String... args) {
    System.out.println(greeting);
}
