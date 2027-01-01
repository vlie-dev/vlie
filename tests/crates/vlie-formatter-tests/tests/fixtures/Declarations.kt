package p
import a.A
data class User(val id:Long,val name:String):A{
fun greet(x:Int):String=when(x){
1->"one"
else->"other"
}
fun run(xs:List<String>){xs.map{it.length}.filter{it>0}}
}
object Guest:A
val fn = { /* keep */ }
enum class E(val v:Int){A(1),B(2); fun double() = v * 2}
enum class Color{RED,GREEN, // second
BLUE}
enum class State{A, /* next */ B,C /* last */; fun f() {}}
fun refs(x:Int){
val c=::println
val d=String::length
when(x){1->::foo
else->::bar}
}
