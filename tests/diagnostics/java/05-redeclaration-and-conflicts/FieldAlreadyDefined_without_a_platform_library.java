//! tests: J05006 field-without-a-platform-library
//! tests: J05005 local-without-a-platform-library
//! tests: J05007 method-without-a-platform-library
//! workspace-classpath: no-jdk
//! compilation: J33062
//! verdict: javac 27.0.1.1 reject h=9fb1441f01ed6f8f compiler.err.already.defined(-,kindname.variable)@9:41 compiler.err.already.defined(-,kindname.variable)@12:44 compiler.err.already.defined(-,kindname.variable)@16:45 compiler.err.already.defined(-,kindname.method)@19:43
// Without a platform library, `String` is unresolved where it is used. Two
// declarations of one name still conflict, whatever their types are.
class OneUnresolved { int value; String value; }
//                               ^ J06007
//                                      ^ J05006
class BothUnresolved { String text; String text; }
//                     ^ J06007
//                                  ^ J06007
//                                         ^ J05006
class Locals { void f() { int count; String count; } }
//                                   ^ J06007
//                                          ^ J05005
class Methods { void f(String a) { } void f(String b) { } }
//                     ^ J06007
//                                        ^ J05007
//                                          ^ J06007
