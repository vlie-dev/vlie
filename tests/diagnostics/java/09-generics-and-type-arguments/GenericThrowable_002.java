//! verdict: javac 27.0.1.1 reject h=9aefdd671199e038 compiler.err.generic.throwable@2:30
class MyThrowable<T> extends Throwable {}
                          // ^^^^^^^^^ J09007 direct-throwable
