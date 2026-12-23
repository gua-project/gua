namespace Gua.Core;

public interface IGuaContext
{
    string GetUiTreeJson();

    string GetUiTreeV3Json() => throw new NotSupportedException("This Gua context does not support semantic_ui_tree_v3.");

    string GetDiagnosticsJson() => throw new NotSupportedException("This Gua context does not support diagnostics capture.");

    GuaVersion GetVersion() => throw new NotSupportedException("This Gua context does not support version inspection.");

    GuaContextStatus GetContextStatus() => throw new NotSupportedException("This Gua context does not support status inspection.");

    GuaResetReport Reset(GuaResetOptions? options = null) => throw new NotSupportedException("This Gua context does not support reset.");

    GuaNodeState GetNodeState(string id);

    string FindNodeById(string id);

    string FindNodeByRole(string role, string? name = null);

    string FindNodeByText(string text);

    GuaQueryResult Query(GuaSelector selector) => throw new NotSupportedException("This Gua context does not support semantic selector queries.");

    bool EnqueueClick(string id);

    GuaActionError EnqueueAction(GuaActionRequest request, out ulong requestId);

    GuaActionCancelResult CancelAction(ulong requestId) => throw new NotSupportedException("This Gua context does not support action cancellation.");

    bool TryPollActionEvent(out GuaActionEvent e);

    bool TryPollActionEvent(ulong requestId, out GuaActionEvent e);

    bool TryPollEvent(out GuaEvent e);
}
