using System.Net;
using Gua.Stride;
using Stride.Core.Mathematics;
using Stride.Engine;
using Stride.Games;
using Stride.Graphics;
using Stride.Rendering;
using Stride.Rendering.Compositing;
using Stride.Rendering.UI;
using Stride.UI;
using Stride.UI.Controls;
using Stride.UI.Panels;

internal sealed class CounterGame : Game
{
    private StrideUiAdapter? adapter;

    [STAThread]
    private static void Main(string[] args)
    {
        using var game = new CounterGame { AutoLoadDefaultSettings = false };
        game.GraphicsDeviceManager.PreferredBackBufferWidth = args.Length > 0 ? int.Parse(args[0]) : 960;
        game.GraphicsDeviceManager.PreferredBackBufferHeight = args.Length > 1 ? int.Parse(args[1]) : 540;
        game.Run();
    }

    protected override Task LoadContent()
    {
        Window.Title = "Gua | Stride UI";
        var camera = new CameraComponent();
        var compositor = GraphicsCompositorHelper.CreateDefault(false, camera: camera, clearColor: new Color(14, 21, 37));
        compositor.RenderFeatures.Add(new UIRenderFeature
        {
            RenderStageSelectors =
            {
                new SimpleGroupToRenderStageSelector
                {
                    RenderStage = compositor.RenderStages.Single(stage => stage.Name == "Transparent"),
                },
            },
        });
        SceneSystem.GraphicsCompositor = compositor;
        var scene = SceneSystem.SceneInstance.RootScene;
        scene.Entities.Add(new Entity { camera });
        scene.Entities.Add(new Entity("Menu")
        {
            new UIComponent
            {
                Page = BuildPage(Content.Load<SpriteFont>("Interface")),
                Resolution = new Vector3(800, 450, 1000),
                ResolutionStretch = ResolutionStretch.FixedWidthAdaptableHeight,
            },
        });

        adapter = new StrideUiAdapter();
        var port = int.Parse(Environment.GetEnvironmentVariable("GUA_BRIDGE_PORT") ?? "8765");
        var key = Environment.GetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY");
        Environment.SetEnvironmentVariable("GUA_STRIDE_LAUNCH_KEY", null);
        var started = key == null
            ? adapter.Runtime.StartInspectorBridge(port)
            : adapter.Runtime.StartNetworkInspectorBridge(IPAddress.Loopback, key, port);
        if (!started)
            throw new InvalidOperationException($"Could not start the Gua loopback bridge on port {port}.");
        Console.WriteLine(adapter.Runtime.InspectorBridgeUrl);
        return Task.CompletedTask;
    }

    private static UIPage BuildPage(SpriteFont font)
    {
        TextBlock Label(string text, float size) => new()
        {
            Font = font, Text = text, TextSize = size, TextColor = Color.White,
            VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Center,
        };
        var panel = new Canvas { Name = "Menu", Width = 400, Height = 300, BackgroundColor = new Color(31, 43, 67) };
        var count = 0;
        var counter = Label("Count 0", 32);
        var increment = new Button
        {
            Content = Label("Increment", 22), Width = 320, Height = 56, BackgroundColor = new Color(0, 127, 121),
        };
        increment.Click += (_, _) => counter.Text = $"Count {++count}";
        var player = new EditText
        {
            Name = "Player", Font = font, Text = "Guest", TextSize = 22, TextColor = Color.White,
            Width = 320, Height = 48, MaxLength = 18, BackgroundColor = new Color(55, 76, 113),
        };
        void Place(UIElement control, float x, float y)
        {
            control.SetCanvasAbsolutePosition(new Vector3(x, y, 0));
            panel.Children.Add(control);
        }
        counter.SetCanvasPinOrigin(new Vector3(0.5f, 0, 0));
        Place(counter, 200, 22);
        Place(increment, 40, 88);
        Place(Label("Player", 17), 40, 176);
        Place(player, 40, 208);
        return new UIPage
        {
            RootElement = new Grid { Name = "Counter", BackgroundColor = new Color(14, 21, 37), Children = { panel } },
        };
    }

    protected override void Draw(GameTime gameTime)
    {
        base.Draw(gameTime);
        adapter?.AfterDraw(this, "counter");
    }

    protected override void Destroy()
    {
        adapter?.Dispose();
        base.Destroy();
    }
}
