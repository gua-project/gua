# Gua .NET NUnit Sample

This sample shows the recommended .NET shape for real tests: use NUnit as the
test runner and use `Gua.Testing` for Gua-specific locators, waits, assertions,
and adapter test loops.

One C# file can contain multiple NUnit tests:

```csharp
[Test]
public void StartClickShowsLoadingText()
{
    using var _ = GuaAssertionScope.UseNUnit(Assert.Fail);
    GuaAssertions.GetByRole(ui, "button", "Start Game").Click();
}
```

For typed diagnostic attachments, set `GuaDiagnosticOptions.AttachmentSink` to
`GuaNUnitAttachments.Add`. The sample helper forwards each absolute path and
media type to `TestContext.AddTestAttachment` without adding NUnit as a
dependency of the reusable Gua packages.

This project intentionally references `Gua.Testing` as a NuGet package instead
of a source `ProjectReference`.

First [pack the matching packages](../../README.md#net-testing) into the local
feed. NuGet selects Core and Testing native assets by RID. Leave the native
directory overrides unset for this package test.

```powershell
dotnet test examples/dotnet-nunit/GuaDotNetNUnitSample.csproj
```

For a Godot process or native runtime shared across tests, create a
`GuaTestSession` in setup, call non-strict `Reset()` to start a new epoch, and
use `Reset(new GuaResetOptions(Strict: true))` in teardown. Strict teardown
reports leaked requests/events and leaves them intact for diagnosis. Logs and
screenshots are preserved by default; select `GuaResetTargets.All` to clear them.

The sample's async wait tests use semantic state and distinct frame/revision
progress as synchronization points. They do not use fixed `Thread.Sleep` or
`Task.Delay` calls to guess when UI work has completed.
