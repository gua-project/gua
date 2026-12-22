using Gua.Core;
using Stride.Core.Mathematics;
using Stride.Engine;
using Stride.Rendering;
using Stride.UI;

namespace Gua.Stride;

internal readonly struct StrideViewport
{
    private readonly Vector2 center;
    private readonly Vector2 scale;
    private readonly float depth;

    public StrideViewport(UIComponent component, int width, int height)
    {
        // Stride 4.3 UIRenderFeature adapts the projection, but lays out the original resolution.
        var resolution = component.Resolution;
        center = new Vector2(width, height) * 0.5f;
        depth = resolution.Z;
        scale = new Vector2(width / resolution.X, height / resolution.Y);
        if (component.ResolutionStretch == ResolutionStretch.FixedWidthAdaptableHeight)
            scale.Y = scale.X;
        if (component.ResolutionStretch == ResolutionStretch.FixedHeightAdaptableWidth)
            scale.X = scale.Y;
    }

    public GuaBounds Bounds(UIElement element)
    {
        // WorldMatrix is centered on the element. Project all four corners of the rendered quad.
        var half = element.RenderSize * 0.5f;
        var min = new Vector2(float.PositiveInfinity);
        var max = new Vector2(float.NegativeInfinity);
        for (int i = 0; i < 4; i++)
        {
            var local = new Vector3((i & 1) == 0 ? -half.X : half.X, (i & 2) == 0 ? -half.Y : half.Y, 0);
            var world = Vector3.TransformCoordinate(local, element.WorldMatrix);
            var point = center + new Vector2(world.X * scale.X, world.Y * scale.Y) * (depth / (depth + world.Z));
            min = Vector2.Min(min, point);
            max = Vector2.Max(max, point);
        }
        var size = max - min;
        return float.IsFinite(min.X) && float.IsFinite(min.Y) && float.IsFinite(size.X) && float.IsFinite(size.Y)
            ? new GuaBounds(min.X, min.Y, size.X, size.Y)
            : default;
    }
}
