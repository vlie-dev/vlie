//! no-stdlib-modules: coreCommon commonMain
//! verdict: kotlinc 2.5.0 reject h=bcc258a048cab532 NOT_A_MULTIPLATFORM_COMPILATION@19:1 EXPECT_AND_ACTUAL_IN_THE_SAME_MODULE@19:15 NOT_A_MULTIPLATFORM_COMPILATION@27:1 EXPECT_AND_ACTUAL_IN_THE_SAME_MODULE@27:15 NOT_A_MULTIPLATFORM_COMPILATION@29:5 NOT_A_MULTIPLATFORM_COMPILATION@30:5 CANNOT_INFER_PARAMETER_TYPE@32:60 ARGUMENT_TYPE_MISMATCH@32:64
// Regression for #2859: Kotlin actual overrides preserve type-parameter bounds
// across expect/actual and multi-module boundaries in generic delegate calls.
// ===== file: delegate/DelegateApi.kt =====
// MODULE: coreCommon
package probe.delegate

interface Dim
interface Tensor<T, D : Dim>
interface MathOps {
    fun <T : Number, D : Dim> sum(a: Tensor<T, D>): T
    fun <T : Number, D : Dim> cos(a: Tensor<T, D>): Tensor<Double, D>
}
// ===== file: delegate/DelegateExpected.kt =====
// MODULE: commonMain -> deps:coreCommon
package probe.delegate

expect object DelegatingMath : MathOps {
    override fun <T : Number, D : Dim> sum(a: Tensor<T, D>): T
    override fun <T : Number, D : Dim> cos(a: Tensor<T, D>): Tensor<Double, D>
}
// ===== file: delegate/DelegateActual.kt =====
// MODULE: desktopMain -> deps:coreCommon refines:commonMain
package probe.delegate

actual object DelegatingMath : MathOps {
    private val delegate: MathOps get() = TODO()
    actual override fun <T : Number, D : Dim> sum(a: Tensor<T, D>): T = delegate.sum(a)
    actual override fun <T : Number, D : Dim> cos(a: Tensor<T, D>): Tensor<Double, D> = delegate.cos(a)

    fun <T, D : Dim> badSum(a: Tensor<T, D>): T = delegate.sum(a) //~ K10005
}
