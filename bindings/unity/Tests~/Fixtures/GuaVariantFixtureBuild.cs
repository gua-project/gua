using System;
using System.IO;
using UnityEditor;
using UnityEditor.SceneManagement;
using UnityEditor.Build;
using UnityEditor.Build.Reporting;
public static class GuaVariantFixtureBuild {
    public static void Run() {
        var scene=EditorSceneManager.NewScene(NewSceneSetup.EmptyScene,NewSceneMode.Single);
        EditorSceneManager.SaveScene(scene,"Assets/Consumer.unity");
        PlayerSettings.SetScriptingBackend(NamedBuildTarget.Standalone,ScriptingImplementation.Mono2x);
        var report=BuildPipeline.BuildPlayer(new BuildPlayerOptions {scenes=new[]{"Assets/Consumer.unity"},target=BuildTarget.StandaloneWindows64,
            locationPathName="Player/Consumer.exe",options=Environment.GetEnvironmentVariable("GUA_BUILD_VARIANT")=="development" ? BuildOptions.Development : BuildOptions.None});
        if(report.summary.result!=BuildResult.Succeeded) throw new Exception("Variant Player build failed");
    }
}
