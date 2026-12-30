//! verdict: kotlinc 2.5.0 accept h=0e4235585623c6bc
//! expect: none
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import Destination.Analyses
import Destination.Analysis
import Destination.Apps
import Destination.Leak
import Destination.Leaks

@Target(AnnotationTarget.FUNCTION, AnnotationTarget.TYPE)
annotation class Composable
sealed class Destination {
    class Analyses : Destination()
    class Analysis : Destination()
    object Apps : Destination()
    class Leak : Destination()
    object Leaks : Destination()
}
class ScreenState(val destination: Destination)
open class ViewModel
class AnalysesModel : ViewModel()
class AnalysisModel : ViewModel()
class AppsModel : ViewModel()
class LeakModel : ViewModel()
inline fun <reified T : ViewModel> viewModel(): T = error("")
@Composable fun analyses(viewModel: AnalysesModel = viewModel()) {}
@Composable fun analysis(viewModel: AnalysisModel = viewModel()) {}
@Composable fun apps(viewModel: AppsModel = viewModel()) {}
@Composable fun leak(viewModel: LeakModel = viewModel()) {}
interface AnimatedContentScope
interface TransitionScope<S> { val targetState: S }
class ContentTransform
fun <S> AnimatedContent(targetState: S, transitionSpec: TransitionScope<S>.() -> ContentTransform,
                         content: @Composable AnimatedContentScope.(S) -> Unit) {}
interface BoxScope
fun Box(content: @Composable BoxScope.() -> Unit) {}
@Composable fun screenHost(current: ScreenState) {
    AnimatedContent(targetState = current, transitionSpec = { ContentTransform() }) { targetState ->
        Box {
            when (targetState.destination) {
                is Analyses -> analyses()
                is Analysis -> analysis()
                Apps -> apps()
                is Leak -> leak()
                Leaks -> TODO()
            }
        }
    }
}
