@file:JvmName("X")
package a.b
import x.Y as Z
interface Shape<in T,out U:Any>:Base<T>where T:Comparable<T>,U:Other{val area:Int
get()=1
var name:String
get()=field
set(value){field=value}
val lazy by lazy{1}
}
abstract class A<T>private constructor(val x:Int=1,vararg y:String):B(x),C by d{
constructor(a:Int):this(a,"b"){init(a)}
init{check(x)}
companion object{const val N=1}
inline fun<reified R>g(crossinline f:R.(Int)->Unit):R?where R:Any=null
operator fun get(i:Int)=this[i,1]
}
val f=fun(x:Int):Int{return x}
val g={a:Int,(b,c):P->a+b}
val o=object:Runnable{override fun run(){super<A>.run();this@A.run()}}
val e=a as?String?:b!!.c?.d to e shl 2 until 3
val r=::f
val s=String::length
val l=[1,2]
val u=x is String&&y !is Int||z in xs&&w !in xs
fun spread()=f(*xs,name=1,){it}
val veryLong=firstOperandOfTheSum+secondOperandOfTheSum*thirdOperandOfTheSum-fourthOperandOfTheSum/fifthOperandOfTheSum
val cond=firstConditionThatIsLong&&secondConditionThatIsLong||thirdConditionThatIsLong&&fourthConditionThatIsLong
fun manyParameters(firstParameterOfTheFunction:Int,secondParameterOfTheFunction:Int,thirdParameterOfTheFunction:Int)=1
typealias T1=(Int,suspend(String)->Unit)->Map<String,*>
data object D
fun interface F{fun f()}
