using Godot;
using Gua.Core;
using Gua.Runtime;

namespace Gua.Godot;

public sealed class GuaGodotRuntime : IDisposable
{
    private GuaRuntime? _runtime;
    private Control? _attachedRoot;
    private readonly Dictionary<string, BaseButton> _buttonsById = new(StringComparer.Ordinal);
    private readonly Dictionary<ulong, (BaseButton Button, string Id, Action Handler)> _connectedButtons = new();
    private readonly HashSet<ulong> _suppressedButtonSignals = new();
    private bool _screenshotCaptureRunning;
    private bool _dispatching;
    private ulong _lastClockTicksUsec;
    private bool _clockPumpEnabled;

    public GuaGodotRuntime()
    {
        System.Environment.SetEnvironmentVariable(
            "GUA_RUNTIME_NATIVE_DIR",
            ProjectSettings.GlobalizePath("res://addons/gua/bin"));
        _runtime = new GuaRuntime();
        _runtime.SetGodotPluginVersion("0.1.0");
        // This small managed example reflects ordinary button clicks only.
        // The composite scene uses the distributed addon instead.
        _runtime.EnableCompositeUi(GuaUiFeatures.TreeV3);
    }

    public bool InspectorBridgeRunning
    {
        get
        {
            ThrowIfDisposed();
            return _runtime!.InspectorBridgeRunning;
        }
    }

    public string InspectorBridgeUrl
    {
        get
        {
            ThrowIfDisposed();
            return _runtime!.InspectorBridgeUrl;
        }
    }

    public bool StartInspectorBridge(int port = 8765)
    {
        ThrowIfDisposed();
        return _runtime!.StartInspectorBridge(port);
    }

    public void BeginFrame(string screen)
    {
        ThrowIfDisposed();
        _runtime!.BeginFrame(screen);
    }

    public void EndFrame()
    {
        ThrowIfDisposed();
        _runtime!.EndFrame();
    }

    public void RegisterNode(
        string id,
        string role,
        string label,
        Rect2 bounds,
        bool visible = true,
        bool enabled = true)
    {
        ThrowIfDisposed();
        _runtime!.RegisterNode(new GuaNodeDescriptor(id, role, label,
            new GuaBounds(bounds.Position.X, bounds.Position.Y, bounds.Size.X, bounds.Size.Y), visible, enabled));
    }

    public void RegisterControlNode(string id, string role, string label, Control control, bool enabled)
    {
        var disabled = control is BaseButton { Disabled: true };
        RegisterNode(
            id,
            role,
            label,
            new Rect2(control.GlobalPosition, control.Size),
            control.Visible,
            enabled && !disabled);
    }

    public void Attach(Control root)
    {
        ThrowIfDisposed();
        _attachedRoot = root ?? throw new ArgumentNullException(nameof(root));
        _lastClockTicksUsec = Time.GetTicksUsec();
        if (!_clockPumpEnabled)
        {
            _runtime!.EnableVirtualClockAdapter();
            _clockPumpEnabled = true;
        }
    }

    public void SyncAttachedTree(string screen)
    {
        ThrowIfDisposed();
        if (_attachedRoot is null)
        {
            throw new InvalidOperationException("Gua Godot runtime is not attached to a root Control.");
        }

        PumpClock();
        BeginFrame(screen);
        _buttonsById.Clear();
        CollectControl(_attachedRoot, _attachedRoot);
        foreach (var (key, entry) in _connectedButtons.ToArray())
            if (!_buttonsById.TryGetValue(entry.Id, out var current) || current != entry.Button)
                DisconnectButton(key);
        if (!_runtime!.TryEndFrame()) throw new InvalidOperationException("Gua rejected the sample UI frame.");
        if (_dispatching) return;
        _dispatching = true;
        try { DispatchActions(); }
        finally { _dispatching = false; }
        if (_runtime != null) ScheduleScreenshotCapture();
    }

    /// <summary>Clock used by game logic that participates in Gua virtual-time control.</summary>
    public GuaRuntimeClock Clock
    {
        get
        {
            ThrowIfDisposed();
            return _runtime!.Clock;
        }
    }

    public void AdvanceClock(TimeSpan unscaledDelta)
    {
        ThrowIfDisposed();
        Clock.Advance(unscaledDelta);
        _lastClockTicksUsec = Time.GetTicksUsec();
    }

    public void AdvanceClockMilliseconds(double unscaledDeltaMilliseconds)
    {
        ThrowIfDisposed();
        Clock.AdvanceMilliseconds(unscaledDeltaMilliseconds);
        _lastClockTicksUsec = Time.GetTicksUsec();
    }

    public bool EnqueueClick(string id)
    {
        ThrowIfDisposed();
        return _runtime!.EnqueueClick(id);
    }

    public bool ConsumeClickRequest(string id)
    {
        ThrowIfDisposed();
        return _runtime!.ConsumeClickRequest(id);
    }

    public bool EmitClick(string id)
    {
        ThrowIfDisposed();
        return _runtime!.EmitClick(id);
    }

    public void ClickByRole(string role, string label)
    {
        ThrowIfDisposed();
        var nodeId = _runtime!.FindNodeByRole(role, label) ?? throw new InvalidOperationException($"Gua node not found by role and name: {role}, {label}");
        if (!EnqueueClick(nodeId)) throw new InvalidOperationException($"Gua node is not clickable: {nodeId}");
    }

    public bool TryPollEvent(out GuaEvent e)
    {
        ThrowIfDisposed();
        return _runtime!.TryPollEvent(out e);
    }

    public void AddLog(GuaLogLevel level, string message)
    {
        ThrowIfDisposed();
        _runtime!.AddLog((int)level, message);
    }

    public string GetUiTreeJson()
    {
        ThrowIfDisposed();
        return _runtime!.GetUiTreeJson();
    }

    public void Dispose()
    {
        foreach (var key in _connectedButtons.Keys.ToArray()) DisconnectButton(key);
        _buttonsById.Clear();
        _runtime?.Dispose();
        _runtime = null;
    }

    private void ThrowIfDisposed()
    {
        if (_runtime is null)
        {
            throw new ObjectDisposedException(nameof(GuaGodotRuntime));
        }
    }

    private void PumpClock()
    {
        var ticksUsec = Time.GetTicksUsec();
        var elapsedUsec = ticksUsec >= _lastClockTicksUsec ? ticksUsec - _lastClockTicksUsec : 0;
        _lastClockTicksUsec = ticksUsec;
        Clock.AdvanceMilliseconds(elapsedUsec / 1000.0);
    }

    private void CollectControl(Control root, Control control)
    {
        if (!GodotObject.IsInstanceValid(control) || control.IsQueuedForDeletion()) return;
        var id = GetControlId(root, control);
        var role = GetControlRole(control);
        var label = GetControlLabel(control);
        var enabled = IsControlEnabled(control);
        RegisterReflectedNode(id, role, label, control, enabled);

        if (control is BaseButton button)
        {
            _buttonsById[id] = button;
            ConnectButtonPressed(button, id);
        }

        foreach (var child in control.GetChildren())
        {
            if (child is Control childControl)
            {
                CollectControl(root, childControl);
            }
        }
    }

    private void RegisterReflectedNode(string id, string role, string label, Control control, bool enabled)
    {
        long? caretPosition = null, selectionStart = null, selectionEnd = null, selected = null;
        double? x = null, y = null, maxX = null, maxY = null, value = null, min = null, max = null;
        if (control is LineEdit line)
        {
            caretPosition = line.CaretColumn;
            selectionStart = line.HasSelection() ? line.GetSelectionFromColumn() : caretPosition;
            selectionEnd = line.HasSelection() ? line.GetSelectionToColumn() : caretPosition;
        }
        else if (control is TextEdit edit)
        {
            caretPosition = edit.GetCaretColumn();
            selectionStart = edit.HasSelection() ? edit.GetSelectionFromColumn() : caretPosition;
            selectionEnd = edit.HasSelection() ? edit.GetSelectionToColumn() : caretPosition;
        }
        if (control is ScrollContainer sc)
        {
            x = sc.ScrollHorizontal; y = sc.ScrollVertical;
            maxX = sc.GetHScrollBar().MaxValue; maxY = sc.GetVScrollBar().MaxValue;
        }
        if (control is global::Godot.Range rangeControl)
        {
            value = rangeControl.Value; min = rangeControl.MinValue; max = rangeControl.MaxValue;
        }
        if (control is OptionButton option) selected = option.Selected;
        else if (control is ItemList list) { var items = list.GetSelectedItems(); selected = items.Length == 0 ? -1 : items[0]; }
        else if (control is TabContainer tabs) selected = tabs.CurrentTab;

        _runtime!.RegisterNode(new GuaNodeDescriptor(id, role, label,
            new GuaBounds(control.GlobalPosition.X, control.GlobalPosition.Y, control.Size.X, control.Size.Y),
            control.IsVisibleInTree(), enabled, Focused: control.HasFocus(), CaretPosition: caretPosition,
            SelectionStart: selectionStart, SelectionEnd: selectionEnd, ScrollX: x, ScrollY: y,
            ScrollMaxX: maxX, ScrollMaxY: maxY, RangeValue: value, RangeMin: min, RangeMax: max,
            SelectedIndex: selected)
        {
            Lifetime = control.GetInstanceId(),
            Actions = control is BaseButton ? [GuaActionType.Click] : [],
        });
    }

    private void DispatchActions()
    {
        while (_runtime != null && _runtime.TryConsumeNextAction(out var request))
        {
            var error = GuaActionError.None;
            if (request.Action != GuaActionType.Click) error = GuaActionError.Unsupported;
            else if (request.NodeId == null || !_buttonsById.TryGetValue(request.NodeId, out var button) ||
                !GodotObject.IsInstanceValid(button) || button.IsQueuedForDeletion() || !button.IsInsideTree() ||
                !GodotObject.IsInstanceValid(_attachedRoot) || !_attachedRoot!.IsAncestorOf(button) && _attachedRoot != button ||
                GetControlId(_attachedRoot, button) != request.NodeId)
                error = GuaActionError.NodeNotFound;
            else if (!button.IsVisibleInTree()) error = GuaActionError.Hidden;
            else if (button.Disabled) error = GuaActionError.Disabled;
            else
            {
                var key = button.GetInstanceId();
                _suppressedButtonSignals.Add(key);
                try { button.EmitSignal(BaseButton.SignalName.Pressed); }
                finally { _suppressedButtonSignals.Remove(key); }
            }
            _runtime?.EmitActionResult(request, error == GuaActionError.None, error);
        }
    }

    private void ScheduleScreenshotCapture()
    {
        if (_screenshotCaptureRunning || _attachedRoot is null) return;
        if (!_runtime!.TryConsumeScreenshotRequest(out var request)) return;
        if (DisplayServer.GetName() == "headless")
        {
            _runtime.CompleteScreenshot(request, GuaScreenshotAvailability.Headless);
            return;
        }
        _screenshotCaptureRunning = true;
        CaptureScreenshotAfterDrawAsync(request);
    }

    private async void CaptureScreenshotAfterDrawAsync(GuaScreenshotRequest request)
    {
        try
        {
            if (DisplayServer.GetName() == "headless")
            {
                _runtime!.CompleteScreenshot(request, GuaScreenshotAvailability.Headless);
                return;
            }
            await _attachedRoot!.ToSignal(RenderingServer.Singleton, RenderingServer.SignalName.FramePostDraw);
            using var image = _attachedRoot.GetViewport().GetTexture().GetImage();
            if (image is null || image.IsEmpty())
            {
                _runtime!.CompleteScreenshot(request, GuaScreenshotAvailability.RenderingDisabled);
                return;
            }
            var png = image.SavePngToBuffer();
            var uri = "data:image/png;base64," + Convert.ToBase64String(png);
            _runtime!.CompleteScreenshot(request, GuaScreenshotAvailability.Available, uri, image.GetWidth(), image.GetHeight());
        }
        finally
        {
            _screenshotCaptureRunning = false;
            ScheduleScreenshotCapture();
        }
    }

    private void ConnectButtonPressed(BaseButton button, string id)
    {
        var key = button.GetInstanceId();
        if (_connectedButtons.TryGetValue(key, out var old) && old.Id == id) return;
        DisconnectButton(key);
        void Pressed()
        {
            if (!_suppressedButtonSignals.Contains(key)) EmitClick(id);
        }
        button.Pressed += Pressed;
        _connectedButtons.Add(key, (button, id, Pressed));
    }

    private void DisconnectButton(ulong key)
    {
        if (_connectedButtons.Remove(key, out var entry) && GodotObject.IsInstanceValid(entry.Button))
            entry.Button.Pressed -= entry.Handler;
    }

    private static string GetControlId(Control root, Control control)
    {
        if (control.HasMeta("gua_id"))
        {
            return control.GetMeta("gua_id").AsString();
        }

        if (control == root)
        {
            return "root";
        }

        return root.GetPathTo(control).ToString();
    }

    private static string GetControlRole(Control control)
    {
        return control switch
        {
            CheckBox => "checkbox",
            BaseButton => "button",
            Label => "text",
            LineEdit => "textbox",
            TextEdit => "textbox",
            Slider => "slider",
            _ => "panel",
        };
    }

    private static string GetControlLabel(Control control)
    {
        return control switch
        {
            Button button => button.Text,
            Label label => label.Text,
            LineEdit lineEdit => lineEdit.Text,
            TextEdit textEdit => textEdit.Text,
            _ => control.Name,
        };
    }

    private static bool IsControlEnabled(Control control)
    {
        return control switch
        {
            BaseButton button => !button.Disabled,
            LineEdit lineEdit => lineEdit.Editable,
            TextEdit textEdit => textEdit.Editable,
            _ => false,
        };
    }
}
