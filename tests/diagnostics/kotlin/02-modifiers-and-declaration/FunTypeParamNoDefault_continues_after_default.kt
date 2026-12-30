//! verdict: kotlinc 2.5.0 reject h=a692d434d9140ca8 UNSUPPORTED@2:32
typealias Callback = (x: Int = 1, y: String) -> Int
                          // ^ K02002 continues-after-default
val ok: Int = 1
