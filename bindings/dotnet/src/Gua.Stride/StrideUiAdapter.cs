using System.Reflection;
using System.Diagnostics;
using System.Runtime.CompilerServices;
using Gua.Core;
using Gua.Runtime;
using Stride.Engine;
using Stride.Graphics;
using Stride.UI;
using Stride.UI.Controls;
using Stride.UI.Events;
using Stride.UI.Panels;

namespace Gua.Stride;

/// <summary>Owns one runtime and reflects Stride's full-screen UI after layout on the game thread.</summary>
public sealed partial class StrideUiAdapter : IDisposable
{
    private readonly int gameThread = Environment.CurrentManagedThreadId;
    private readonly Dictionary<string, UIElement> targets = new(StringComparer.Ordinal);
    private Dictionary<UIElement, string> ids = new(ReferenceEqualityComparer.Instance);
    private Dictionary<UIElement, string> nextIds = new(ReferenceEqualityComparer.Instance);
    private static readonly ConditionalWeakTable<EditText, object> SensitiveEdits = new();
    private ulong sequence;
    private RoutedEventArgs? automatedClick;
    private bool disposed;
    private long? inputTimestamp;

    public GuaRuntime Runtime { get; } = new([GuaActionType.Click, GuaActionType.SetValue,
        GuaActionType.Select, GuaActionType.Expand, GuaActionType.Collapse, GuaActionType.Scroll]);

    public StrideUiAdapter()
    {
        Runtime.EnableCompositeUi();
        var assembly = typeof(StrideUiAdapter).Assembly;
        var version = assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion;
        Runtime.SetAdapterVersion("stride", version?.Split('+')[0] ?? assembly.GetName().Version!.ToString());
    }

    /// <summary>Call from Game.Update for a simulation explicitly bound on Runtime.
    /// When input is enabled, pass its synchronous owner-aware handler here. The
    /// safety clock stays independent of GameTime.Elapsed and draw frequency.</summary>
    public int UpdateSimulation(Func<GuaGameInputRequest, bool>? applyInput = null)
    {
        CheckThread();
        ObjectDisposedException.ThrowIf(disposed, this);
        if (applyInput is not null)
        {
            var now = Stopwatch.GetTimestamp();
            Runtime.TickGameInputLeases(Stopwatch.GetElapsedTime(inputTimestamp ?? now, now));
            inputTimestamp = now;
            while (Runtime.TryConsumeGameInput(out var request))
            {
                var applied = false;
                try { applied = applyInput(request); }
                finally { if (!disposed) Runtime.CompleteGameInput(request, applied, applied ? 0 : -4); }
                if (disposed) return 0;
            }
        }
        return Runtime.PumpGameTime();
    }

    /// <summary>Call once after base.Draw and before presenting the back buffer.</summary>
    public void AfterDraw(Game game, string? screen = null)
    {
        CheckThread();
        var buffer = game.GraphicsDevice.Presenter.BackBuffer;
        var scene = game.SceneSystem.SceneInstance;
        Publish(FindComponents(scene), buffer.Width, buffer.Height, screen ?? scene?.RootScene?.Name);
        if (!disposed && Runtime.TryConsumeScreenshotRequest(out var capture))
        {
            using var png = new MemoryStream();
            try
            {
                buffer.Save(game.GraphicsContext.CommandList, png, ImageFileType.Png);
                Runtime.TryCompleteScreenshot(capture, GuaScreenshotAvailability.Available,
                    "data:image/png;base64," + Convert.ToBase64String(png.GetBuffer(), 0, (int)png.Length),
                    buffer.Width, buffer.Height);
            }
            catch (Exception)
            {
                Runtime.TryCompleteScreenshot(capture, GuaScreenshotAvailability.Unsupported);
            }
        }
    }

    private static IEnumerable<UIComponent> FindComponents(SceneInstance? scene)
    {
        if (scene is null) yield break;
        foreach (var entity in scene)
            foreach (var component in entity.Components)
                if (component is UIComponent ui) yield return ui;
    }

    internal void Publish(IEnumerable<UIComponent> components, int width, int height, string? screen = null)
    {
        CheckThread();
        ObjectDisposedException.ThrowIf(disposed, this);
        nextIds.Clear();
        targets.Clear();
        frame.Clear();
        logical.Clear();
        nextBindings.Clear();
        var version = providerVersion;
        Runtime.BeginFrame(string.IsNullOrWhiteSpace(screen) ? "stride" : screen);
        foreach (var component in components)
        {
            if (component is not { Enabled: true, IsFullScreen: true, Page.RootElement: { } root }) continue;
            var viewport = new StrideViewport(component, width, height);
            Visit(root, viewport, null, true, true);
        }
        // A provider removed while collecting another subtree must never receive an old request.
        if (disposed || version != providerVersion || !PublishFrame()) return;
        (bindings, nextBindings) = (nextBindings, bindings);
        nextBindings.Clear();

        foreach (var element in ids.Keys)
            if (element is Button button && !nextIds.ContainsKey(button))
                button.RemoveHandler(ButtonBase.ClickEvent, OnClick);
        foreach (var element in nextIds.Keys)
            if (element is Button button && !ids.ContainsKey(button))
                button.AddHandler(ButtonBase.ClickEvent, OnClick, handledEventsToo: true);
        (ids, nextIds) = (nextIds, ids);
        nextIds.Clear();

        // A handler may replace the entire page. Rebuild before dispatching another request.
        if (Runtime.TryConsumeNextAction(out var request)) Dispatch(request);
    }

    private void Visit(UIElement element, StrideViewport viewport, string? parent, bool visible, bool enabled)
    {
        if (nextIds.ContainsKey(element)) return;
        if (element is not (Panel or Button or TextBlock or EditText or ModalElement) && element.VisualChildren.Count == 0) return;
        // Names, sibling indices and even serialized element GUIDs can be reused by a new page.
        if (!ids.TryGetValue(element, out var id)) id = $"stride-{++sequence}";
        nextIds.Add(element, id);
        visible &= element.IsVisible && element.Opacity > 0;
        enabled &= element.IsEnabled;
        var bounds = viewport.Bounds(element);
        var name = element.Name ?? string.Empty;
        var node = new GuaNodeDescriptor(id, "panel", name, bounds, visible, enabled, parent);
        switch (element)
        {
            case ModalElement dialog:
                node = node with { Role = "dialog", Modal = dialog.IsModal };
                break;
            case Button button:
                var caption = button.Content is TextBlock { IsVisible: true, Opacity: > 0 } content ? content.Text : null;
                node = node with
                {
                    Role = "button", Label = string.IsNullOrEmpty(caption) ? name : caption,
                    Text = caption, Pressed = button.IsPressed, Enabled = enabled && button.CanBeHitByUser,
                };
                targets.Add(id, button);
                break;
            case TextBlock text:
                node = node with { Role = "text", Label = text.Text ?? name, Text = text.Text };
                break;
            case EditText edit:
                var sensitive = (edit.InputType & EditText.InputTypeFlags.Password) != 0 ||
                    SensitiveEdits.TryGetValue(edit, out _);
                node = node with
                {
                    Role = "textbox", Enabled = enabled && edit.CanBeHitByUser && !edit.IsReadOnly,
                    Text = sensitive ? null : edit.Text, Value = sensitive ? null : edit.Text,
                    Focused = edit.IsSelectionActive,
                    CaretPosition = sensitive ? null : edit.CaretPosition,
                    SelectionStart = sensitive ? null : edit.SelectionStart,
                    SelectionEnd = sensitive ? null : edit.SelectionStart + edit.SelectionLength,
                };
                targets.Add(id, edit);
                break;
        }
        // Standard IDs are unique per live element. Never infer additional operations from a role.
        node = node with
        {
            Lifetime = 1,
            Actions = node.Role switch
            {
                "button" => [GuaActionType.Click],
                "textbox" => [GuaActionType.SetValue],
                _ => []
            }
        };
        frame.Add(node);
        if (element is Panel panel && providers.TryGetValue(panel, out var provider))
        {
            if (provider.Read() is { } model) CollectModel(provider, id, model, node);
            return;
        }
        foreach (var child in element.VisualChildren)
            Visit(child, viewport, id, visible, enabled);
    }

    private void OnClick(object? sender, RoutedEventArgs args)
    {
        if (!disposed && args != automatedClick && sender == args.Source && ids.TryGetValue(args.Source, out var id))
            Runtime.EmitActionResult(new GuaActionRequest(GuaActionType.Click, id), true);
    }

    private void Dispatch(GuaActionRequest request)
    {
        var error = GuaActionError.None;
        try
        {
            if (logical.TryGetValue(request.NodeId!, out var item)) error = item.Apply(request);
            else if (!targets.TryGetValue(request.NodeId!, out var target)) error = GuaActionError.NodeNotFound;
            else switch (target)
            {
                case Button button when request.Action == GuaActionType.Click:
                    automatedClick = new RoutedEventArgs(ButtonBase.ClickEvent);
                    button.RaiseEvent(automatedClick);
                    break;
                case EditText edit when request.Action == GuaActionType.SetValue:
                    if (request.Sensitive) SensitiveEdits.GetOrCreateValue(edit);
                    edit.Text = request.Value!;
                    break;
                default:
                    error = GuaActionError.Unsupported;
                    break;
            }
        }
        catch (Exception)
        {
            // User handlers may throw. Never include the exception or input in a completion.
            error = GuaActionError.InvalidValue;
        }
        finally { automatedClick = null; }
        // The client may have reset the session while the game handled the event.
        if (!disposed) Runtime.TryEmitActionResult(request, error == GuaActionError.None, error);
    }

    private void CheckThread()
    {
        if (Environment.CurrentManagedThreadId != gameThread)
            throw new InvalidOperationException("Stride UI must be accessed on the game thread.");
    }

    public void Dispose()
    {
        if (disposed) return;
        CheckThread();
        disposed = true;
        foreach (var element in ids.Keys)
            if (element is Button button) button.RemoveHandler(ButtonBase.ClickEvent, OnClick);
        ids.Clear();
        nextIds.Clear();
        targets.Clear();
        frame.Clear();
        logical.Clear();
        providers.Clear();
        bindings.Clear();
        nextBindings.Clear();
        Runtime.Dispose();
    }
}
