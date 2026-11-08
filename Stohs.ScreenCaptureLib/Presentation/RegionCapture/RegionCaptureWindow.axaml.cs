#region License Information (GPL v3)

/*
    ShareX - A program that allows you to take screenshots and share any file type
    Copyright (c) 2007-2026 ShareX Team

    This program is free software; you can redistribute it and/or
    modify it under the terms of the GNU General Public License
    as published by the Free Software Foundation; either version 2
    of the License, or (at your option) any later version.

    This program is distributed in the hope that it will be useful,
    but WITHOUT ANY WARRANTY; without even the implied warranty of
    MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
    GNU General Public License for more details.

    You should have received a copy of the GNU General Public License
    along with this program; if not, write to the Free Software
    Foundation, Inc., 51 Franklin Street, Fifth Floor, Boston, MA  02110-1301, USA.

    Optionally you can also view the license at <http://www.gnu.org/licenses/>.
*/

#endregion License Information (GPL v3)

#nullable enable

using Avalonia;
using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Markup.Xaml;
using Avalonia.Media;
using Avalonia.Media.Imaging;
using Avalonia.Platform;
using Avalonia.Threading;
using Avalonia.VisualTree;
using Stohs.AvaloniaUI.Input;
using Stohs.AvaloniaUI.Theming;
using Stohs.HelpersLib;
using Stohs.ImageEditor.Core.Annotations;
using Stohs.ImageEditor.Presentation.Controls;
using Stohs.ImageEditor.Presentation.ViewModels;
using Stohs.ImageEditor.Presentation.Views;
using SkiaSharp;
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Linq;
using System.Threading;
using System.Threading.Tasks;
using AvaloniaCanvas = Avalonia.Controls.Canvas;
using DrawingColor = System.Drawing.Color;
using DrawingPoint = System.Drawing.Point;
using DrawingRectangle = System.Drawing.Rectangle;

namespace Stohs.ScreenCaptureLib.Presentation.RegionCapture;

public partial class RegionCaptureWindow : Window
{
    private TaskCompletionSource<AvaloniaRegionCaptureResult?>? _completionSource;
    private CancellationTokenSource? _captureCts;
    private int _captureGeneration;
    private bool _captureActive;
    private bool _openStarted;
    private bool _initialized;
    private bool _workspaceInitialized;
    private bool _cursorBitmapInserted;
    private bool _requestScreenshotDisposed;
    private bool _requestCursorDisposed;
    private IDisposable? _cursorLock;
    private DrawingRectangle _lastScreenBounds;
    private double _lastScaling = 1;

    private AvaloniaRegionCaptureRequest? _request;
    private AvaloniaRegionCaptureResult? _pendingResult;
    private EditorView _editorWorkspace = null!;
    private MainViewModel? _viewModel;
    private Grid _regionInputSurface = null!;
    private RegionSelectionOverlay _regionOverlay = null!;
    private AvaloniaCanvas _regionResizeNodeCanvas = null!;
    private LayoutTransformControl _regionTransform = null!;
    private Grid _captureToolbar = null!;
    private AnnotationToolbar _annotationToolbar = null!;
    private Button _regionToolButton = null!;
    private StackPanel _magnifierPanel = null!;
    private Grid _magnifierView = null!;
    private Image _magnifierImage = null!;
    private MagnifierPixelGrid _magnifierPixelGrid = null!;
    private Border _pointerInfoPanel = null!;
    private TextBlock _pointerInfoText = null!;
    private Border _selectionInfoPanel = null!;
    private TextBlock _selectionInfoText = null!;
    private WriteableBitmap? _magnifierBitmap;
    private IReadOnlyList<SimpleWindowInfo> _windows = Array.Empty<SimpleWindowInfo>();
    private readonly Dictionary<SelectionResizeNodeKind, Border> _regionResizeNodes = [];
    // Regions already added in multi region mode. The region being drawn or edited is the overlay selection.
    private readonly List<Rect> _regions = [];
    private SimpleWindowInfo? _hoverCandidate;
    private SimpleWindowInfo? _selectedCandidate;
    private readonly Dictionary<IntPtr, UiAutomationControlList> _uiaControlLists = [];
    private readonly Dictionary<IntPtr, UiaCacheBuildState> _uiaCacheBuilds = [];
    private readonly HashSet<IntPtr> _uiaCacheFailed = [];
    private const int MaxConcurrentUiaCacheBuilds = 4;
    private static readonly TimeSpan UiaCacheBuildTimeout = TimeSpan.FromSeconds(2);
    private Task<SimpleWindowInfo?>? _pressUiaTask;
    private CancellationTokenSource? _pressUiaCts;
    private SimpleWindowInfo? _pressUiaFallback;
    private RegionInteraction _interaction;
    private SelectionResizeNodeKind? _resizeNode;
    private Point _pressPoint;
    private Point _lastPointerPoint;
    private Point _lastCreationPoint;
    private Rect _interactionStartRectangle;
    private readonly TranslateTransform _magnifierTransform = new();
    private double _captureToolbarCenterX = double.NaN;
    private double _captureToolbarTop = double.NaN;
    private Size _positionedCaptureToolbarSize;
    private bool _draggingCaptureToolbar;
    private Point _captureToolbarDragOffset;
    private int _imageWidth;
    private int _imageHeight;
    private bool _regionToolActive = true;
    private bool _keyboardInputEnabled;
    private bool _isMovingSelectionDuringCreation;
    private bool _wasControlHeldDuringCreation;
    private bool _suppressNextRightButtonReleaseAction;
    private bool _annotationMiddleButtonPressed;
    private bool _annotationRightButtonPressed;
    private bool _workspaceOwnsScreenshot;
    private bool _resourcesDisposed;
    private bool _closing;
    private Exception? _startupException;

    public RegionCaptureWindow()
    {
        RequestedThemeVariant = ThemeManager.GetCurrentTheme();
        AvaloniaXamlLoader.Load(this);
#if !DEBUG
        Topmost = true;
#endif
        ResolveControls();
        AddHandler(PointerPressedEvent, OnCaptureHostPointerPressed, RoutingStrategies.Tunnel, handledEventsToo: true);
        AddHandler(PointerMovedEvent, OnCaptureHostPointerMoved, RoutingStrategies.Tunnel, handledEventsToo: true);
        AddHandler(PointerReleasedEvent, OnCaptureHostPointerReleased, RoutingStrategies.Tunnel, handledEventsToo: true);
        Opened += OnOpened;
    }

    public RegionCaptureWindow(AvaloniaRegionCaptureRequest request) : this()
    {
        BeginCapture(request);
    }

    public Task<AvaloniaRegionCaptureResult?> CaptureAsync()
    {
        if (_request == null || _completionSource == null)
        {
            throw new InvalidOperationException("A capture request is required.");
        }

        ConfigureInitialPixelBounds();
        Show();

        // Avalonia does not reliably re-raise Opened for a hidden reused
        // window. Start the per-capture open path explicitly; OnOpened is a
        // no-op when it already started for this capture.
        if (!_openStarted)
        {
            _ = OpenCaptureAsync();
        }

        return _completionSource.Task;
    }

    /// <summary>
    /// Begins a capture on a pooled window. The window is shown and the returned
    /// task completes when the capture is finished or cancelled.
    /// </summary>
    public Task<AvaloniaRegionCaptureResult?> CaptureAsync(AvaloniaRegionCaptureRequest request)
    {
        BeginCapture(request);
        return CaptureAsync();
    }

    protected override void OnClosed(EventArgs e)
    {
        _closing = true;
        _captureCts?.Cancel();
        _captureCts?.Dispose();
        _captureCts = null;
        Exception? closeException = _startupException;

        try
        {
            DisposeResources();
        }
        catch (Exception ex)
        {
            closeException ??= ex;
        }
        finally
        {
            if (closeException != null)
            {
                _completionSource?.TrySetException(closeException);
            }
            else
            {
                _completionSource?.TrySetResult(_pendingResult);
            }

            _completionSource = null;
            base.OnClosed(e);
        }
    }

    /// <summary>
    /// Releases the resources owned by this window. Safe to call more than once
    /// and from both the real close path and the pooled discard path.
    /// </summary>
    private void DisposeResources()
    {
        if (_resourcesDisposed)
        {
            return;
        }

        _resourcesDisposed = true;
        _captureActive = false;
        CancelAllUiaCacheBuilds();
        _uiaControlLists.Clear();
        _uiaCacheFailed.Clear();
        CancelPressUia();
        _cursorLock?.Dispose();
        _cursorLock = null;
        _magnifierBitmap?.Dispose();
        _magnifierBitmap = null;
        _captureToolbar.LayoutUpdated -= OnCaptureToolbarLayoutUpdated;
        _editorWorkspace.DetachHostAnnotationToolbar(_annotationToolbar);

        if (_viewModel != null)
        {
            _viewModel.PropertyChanged -= OnViewModelPropertyChanged;
            _viewModel.ToolSelectionRequested -= OnAnnotationToolSelected;
        }

        if (!_workspaceOwnsScreenshot && !_requestScreenshotDisposed)
        {
            _request?.Screenshot.Dispose();
            _requestScreenshotDisposed = true;
        }

        if (_workspaceInitialized)
        {
            _editorWorkspace.DisposeWorkspace();
        }

        _viewModel?.Dispose();
        _viewModel = null;

        if (!_cursorBitmapInserted && !_requestCursorDisposed)
        {
            _request?.CursorBitmap?.Dispose();
            _requestCursorDisposed = true;
        }

        _request = null;
        _pendingResult = null;
    }

    internal bool TryReleaseForReuse()
    {
        if (!_initialized || _captureActive || IsVisible || _resourcesDisposed ||
            _startupException != null)
        {
            return false;
        }

        _lastScreenBounds = _request?.ScreenBounds ?? default;
        _lastScaling = GetInitialScaling();
        return true;
    }

    internal bool CanReuseFor(AvaloniaRegionCaptureRequest request)
    {
        if (_lastScreenBounds.Width <= 0 || _lastScreenBounds.Height <= 0)
        {
            return false;
        }

        double scaling = GetScalingFor(request.ScreenBounds);
        return _lastScreenBounds == request.ScreenBounds &&
            Math.Abs(_lastScaling - scaling) < 0.001;
    }

    internal void DisposePooled()
    {
        if (IsVisible)
        {
            Hide();
        }

        Close();
        DisposeResources();
        _completionSource?.TrySetResult(null);
        _completionSource = null;
    }

    private double GetScalingFor(DrawingRectangle bounds)
    {
        PixelPoint topLeft = new PixelPoint(bounds.X, bounds.Y);
        return Screens.ScreenFromPoint(topLeft)?.Scaling ?? Screens.Primary?.Scaling ?? 1;
    }

    protected override void OnKeyDown(KeyEventArgs e)
    {
        if (_keyboardInputEnabled && !_closing && _request != null &&
            e.Key == Key.Tab && e.KeyModifiers == KeyModifiers.None && _viewModel?.IsModalOpen != true)
        {
            ActivateRegionTool();
            e.Handled = true;
            return;
        }

        if (_keyboardInputEnabled && !_closing && e.Key == Key.H && e.KeyModifiers == KeyModifiers.Control)
        {
            _captureToolbar.Classes.Set("hidden", !_captureToolbar.Classes.Contains("hidden"));
            e.Handled = true;
            return;
        }

        base.OnKeyDown(e);

        if (!_keyboardInputEnabled || _closing || _request == null)
        {
            return;
        }

        if (_regionToolActive && _interaction == RegionInteraction.Creating &&
            (e.Key is Key.LeftShift or Key.RightShift))
        {
            UpdateSelectionDuringCreation(_lastCreationPoint, e.KeyModifiers | KeyModifiers.Shift);
            e.Handled = true;
            return;
        }

        if (e.Key == Key.Enter && HasAnyRegion() && !e.Handled &&
            _viewModel?.IsModalOpen != true && e.Source is not TextBox &&
            FocusManager?.GetFocusedElement() is not TextBox)
        {
            e.Handled = true;
            CompleteSelection();
            return;
        }

        if (_regionToolActive && e.Key == Key.Space)
        {
            e.Handled = true;
            Complete(new Rect(0, 0, _imageWidth, _imageHeight), includeWindowInfo: false);
            return;
        }

        if (_regionToolActive && e.Key == Key.OemTilde)
        {
            e.Handled = true;
            CompleteActiveMonitor();
            return;
        }

        if (_regionToolActive && e.Key is Key.Left or Key.Right or Key.Up or Key.Down)
        {
            int distance = e.KeyModifiers.HasFlag(KeyModifiers.Shift)
                ? RegionCaptureOptions.MoveSpeedMaximum
                : RegionCaptureOptions.MoveSpeedMinimum;
            int dx = e.Key == Key.Left ? -distance : e.Key == Key.Right ? distance : 0;
            int dy = e.Key == Key.Up ? -distance : e.Key == Key.Down ? distance : 0;
            CaptureHelpers.SetCursorPosition(CaptureHelpers.GetCursorPosition().Add(dx, dy));
            e.Handled = true;
            return;
        }

        if (_regionToolActive && e.Key == Key.Delete && HasAnyRegion())
        {
            if (HasValidSelection())
            {
                ClearSelection();
            }
            else
            {
                RemoveRegion(_regions.Count - 1);
            }

            e.Handled = true;
        }
    }

    protected override void OnKeyUp(KeyEventArgs e)
    {
        base.OnKeyUp(e);

        if ((_interaction is RegionInteraction.Creating or RegionInteraction.PendingHover) &&
            (e.Key is Key.LeftCtrl or Key.RightCtrl))
        {
            _isMovingSelectionDuringCreation = false;
            _wasControlHeldDuringCreation = false;
        }

        if (_keyboardInputEnabled && !_closing && _request != null && _regionToolActive &&
            _interaction == RegionInteraction.Creating && (e.Key is Key.LeftShift or Key.RightShift))
        {
            UpdateSelectionDuringCreation(_lastCreationPoint, e.KeyModifiers & ~KeyModifiers.Shift);
            e.Handled = true;
            return;
        }

        if (e.Key != Key.Escape || e.KeyModifiers != KeyModifiers.None || _closing)
        {
            return;
        }

        e.Handled = true;

        if (!_regionToolActive && _editorWorkspace.CancelActiveInteractionOrSelection())
        {
            return;
        }

        CancelCapture();
    }

    private void ResolveControls()
    {
        _editorWorkspace = this.FindControl<EditorView>("EditorWorkspace")!;
        _regionInputSurface = this.FindControl<Grid>("RegionInputSurface")!;
        _regionOverlay = this.FindControl<RegionSelectionOverlay>("RegionOverlay")!;
        _regionResizeNodeCanvas = this.FindControl<AvaloniaCanvas>("RegionResizeNodeCanvas")!;
        _regionTransform = this.FindControl<LayoutTransformControl>("RegionTransform")!;
        _captureToolbar = this.FindControl<Grid>("CaptureToolbar")!;
        _captureToolbar.LayoutUpdated += OnCaptureToolbarLayoutUpdated;
        _annotationToolbar = this.FindControl<AnnotationToolbar>("CaptureAnnotationToolbar")!;
        _regionToolButton = this.FindControl<Button>("RegionToolButton")!;
        _magnifierPanel = this.FindControl<StackPanel>("MagnifierPanel")!;
        _magnifierPanel.RenderTransform = _magnifierTransform;
        _magnifierView = this.FindControl<Grid>("MagnifierView")!;
        _magnifierImage = this.FindControl<Image>("MagnifierImage")!;
        _magnifierPixelGrid = this.FindControl<MagnifierPixelGrid>("MagnifierPixelGrid")!;
        _pointerInfoPanel = this.FindControl<Border>("PointerInfoPanel")!;
        _pointerInfoText = this.FindControl<TextBlock>("PointerInfoText")!;
        _selectionInfoPanel = this.FindControl<Border>("SelectionInfoPanel")!;
        _selectionInfoText = this.FindControl<TextBlock>("SelectionInfoText")!;
    }

    private void EnsureCaptureInitialized()
    {
        if (_initialized)
        {
            return;
        }

        _initialized = true;

        // Host toolbar event hookup is intentionally one-time: the toolbar
        // instance survives across captures and its DataContext is swapped per
        // capture.
        _editorWorkspace.AttachHostAnnotationToolbar(_annotationToolbar);
    }

    /// <summary>
    /// Sets up a new capture on this window. The window may be brand new or a
    /// hidden pooled window; all per-capture state is reset here.
    /// </summary>
    private void BeginCapture(AvaloniaRegionCaptureRequest request)
    {
        _request = request ?? throw new ArgumentNullException(nameof(request));
        _imageWidth = Math.Max(1, request.ScreenBounds.Width);
        _imageHeight = Math.Max(1, request.ScreenBounds.Height);

        _completionSource = new TaskCompletionSource<AvaloniaRegionCaptureResult?>(
            TaskCreationOptions.RunContinuationsAsynchronously);

        _captureCts?.Cancel();
        _captureCts?.Dispose();
        _captureCts = new CancellationTokenSource();
        _captureGeneration++;
        _captureActive = true;
        _openStarted = false;
        _closing = false;
        _startupException = null;
        _pendingResult = null;
        _workspaceOwnsScreenshot = false;
        _cursorBitmapInserted = false;
        _requestScreenshotDisposed = false;
        _requestCursorDisposed = false;
        _cursorLock?.Dispose();
        _cursorLock = null;

        EnsureCaptureInitialized();
        ResetPerCaptureState();
        ApplyCaptureOptions();

        if (request.RegionCaptureOptions.ActiveMonitorMode)
        {
            _cursorLock = Helpers.LockCursorToWindow(this);
        }
    }

    private void ResetPerCaptureState()
    {
        CancelAllUiaCacheBuilds();
        _uiaControlLists.Clear();
        _uiaCacheFailed.Clear();
        CancelPressUia();

        _windows = Array.Empty<SimpleWindowInfo>();
        _regions.Clear();
        _hoverCandidate = null;
        _selectedCandidate = null;
        _interaction = RegionInteraction.None;
        _resizeNode = null;
        _pressPoint = default;
        _lastPointerPoint = default;
        _lastCreationPoint = default;
        _interactionStartRectangle = default;
        _captureToolbarCenterX = double.NaN;
        _captureToolbarTop = double.NaN;
        _positionedCaptureToolbarSize = default;
        _draggingCaptureToolbar = false;
        _captureToolbarDragOffset = default;
        _regionToolActive = true;
        _keyboardInputEnabled = false;
        _isMovingSelectionDuringCreation = false;
        _wasControlHeldDuringCreation = false;
        _suppressNextRightButtonReleaseAction = false;
        _annotationMiddleButtonPressed = false;
        _annotationRightButtonPressed = false;

        _captureToolbar.Classes.Set("hidden", false);
        _annotationToolbar.IsCompact = false;
        _annotationToolbar.MainToolbarCornerRadius = new CornerRadius(0, 0, 4, 4);
        _annotationToolbar.ShowToolOptions = false;

        _regionOverlay.SelectionRectangle = default;
        _regionOverlay.HoverRectangle = default;
        _regionOverlay.Regions = Array.Empty<Rect>();
        _regionOverlay.IsSelectionPending = false;
        _regionOverlay.ShowCursorCrosshair = false;
        _regionOverlay.ShowCenterCrosshair = false;
        SetRegionResizeNodesVisible(false);

        _magnifierTransform.X = 0;
        _magnifierTransform.Y = 0;
        _selectionInfoPanel.IsVisible = false;
        _selectionInfoText.Text = string.Empty;
        _pointerInfoText.Text = string.Empty;

        // Close transient editor state before the old view model is detached.
        _editorWorkspace.CancelActiveInteractionOrSelection();
    }

    private void ApplyCaptureOptions()
    {
        if (_request == null)
        {
            return;
        }

        MainViewModel? previousViewModel = _viewModel;

        MainViewModel viewModel = new(_request.ImageEditorOptions)
        {
            ShowFileMenu = false,
            ShowTaskButtons = false,
            ShowBottomToolbar = false,
            ShowToolbars = false,
            ShowStartScreen = false,
            UseContinueWorkflow = false
        };
        viewModel.SetHostToolbarItems(_request.EnableAnnotations
            ? RegionCaptureToolbar.CreateItems(_request.RegionCaptureOptions.ToolbarItems)
            : []);

        // A capture always starts in region-selection mode. Without this, a
        // remembered annotation tool (for example Rectangle after the previous
        // capture) would keep the editor canvas active and swallow the first
        // selection drag.
        viewModel.ActiveTool = EditorTool.Select;

        viewModel.PropertyChanged += OnViewModelPropertyChanged;
        viewModel.ToolSelectionRequested += OnAnnotationToolSelected;

        _editorWorkspace.DetachWorkspaceViewModel();
        _editorWorkspace.DataContext = viewModel;
        _annotationToolbar.DataContext = viewModel.ToolbarAdapter;
        _annotationToolbar.IsVisible = _request.EnableAnnotations;
        _annotationToolbar.ShowToolOptions = false;

        if (_request.RegionCaptureOptions.CompactToolbar)
        {
            _annotationToolbar.IsCompact = true;
            _annotationToolbar.MainToolbarCornerRadius = new CornerRadius(3);
        }

        _viewModel = viewModel;
        previousViewModel?.Dispose();

        _regionInputSurface.Width = _imageWidth;
        _regionInputSurface.Height = _imageHeight;
        _regionOverlay.DimAlpha = GetDimAlpha(_request.RegionCaptureOptions);
        _regionOverlay.DimAllExceptSelection = _request.RegionCaptureOptions.DimAllExceptSelection;
        _regionOverlay.ShowCenterCrosshair = _request.RegionCaptureOptions.ShowCenterCrosshair;
        _regionOverlay.ShowCursorCrosshair = _request.RegionCaptureOptions.ShowScreenCrosshair;
        _regionInputSurface.Cursor = CursorAssetLoader.GetCrosshairCursor(GetInitialScaling());

        if (_regionResizeNodes.Count == 0)
        {
            InitializeRegionResizeNodes();
        }

        _magnifierView.IsVisible = _request.RegionCaptureOptions.ShowMagnifier;
        ApplyMagnifierShape();
        _pointerInfoPanel.IsVisible = _request.RegionCaptureOptions.ShowInfo;
        _magnifierPanel.IsVisible = _magnifierView.IsVisible || _pointerInfoPanel.IsVisible;
        _regionToolButton.Classes.Set("active", true);
        _viewModel.SetHostToolbarToolsActive(false);
        RequestedThemeVariant = ThemeManager.GetCurrentTheme();
        Title = Localization.Strings.BaseRegionForm_InitializeComponent_Region_capture;
    }

    private void ApplyMagnifierShape()
    {
        if (_request == null)
        {
            return;
        }

        RegionCaptureOptions options = _request.RegionCaptureOptions;
        int magnifierSize = Math.Clamp(options.MagnifierSize,
            RegionCaptureOptions.MagnifierSizeMinimum,
            RegionCaptureOptions.MagnifierSizeMaximum);
        options.MagnifierSize = magnifierSize;
        double outerSize = magnifierSize + 2;

        Control circleOuter = this.FindControl<Control>("MagnifierCircleOuter")!;
        Control circleInner = this.FindControl<Control>("MagnifierCircleInner")!;
        Control squareOuter = this.FindControl<Control>("MagnifierSquareOuter")!;
        Control squareInner = this.FindControl<Control>("MagnifierSquareInner")!;
        bool useSquare = options.UseSquareMagnifier;
        circleOuter.IsVisible = !useSquare;
        circleInner.IsVisible = !useSquare;
        squareOuter.IsVisible = useSquare;
        squareInner.IsVisible = useSquare;

        _magnifierView.Width = outerSize;
        _magnifierView.Height = outerSize;
        circleOuter.Width = outerSize;
        circleOuter.Height = outerSize;
        squareOuter.Width = outerSize;
        squareOuter.Height = outerSize;
        circleInner.Width = magnifierSize;
        circleInner.Height = magnifierSize;
        squareInner.Width = magnifierSize;
        squareInner.Height = magnifierSize;

        Grid magnifierContent = this.FindControl<Grid>("MagnifierContent")!;
        magnifierContent.Width = magnifierSize;
        magnifierContent.Height = magnifierSize;
        _magnifierImage.Width = magnifierSize;
        _magnifierImage.Height = magnifierSize;
        magnifierContent.Clip = useSquare
            ? null
            : new EllipseGeometry(new Rect(0, 0, magnifierSize, magnifierSize));
    }

    private void InitializeRegionResizeNodes()
    {
        double scaling = GetInitialScaling();
        foreach (SelectionResizeNodeKind node in SelectionResizeNode.RectangleNodes)
        {
            Border control = SelectionResizeNode.Create(
                0,
                0,
                node,
                CursorAssetLoader.GetOpenHandCursor(scaling));
            _regionResizeNodeCanvas.Children.Add(control);
            _regionResizeNodes.Add(node, control);
        }
    }

    private void SetRegionResizeNodesVisible(bool visible)
    {
        _regionResizeNodeCanvas.IsVisible = visible;
        if (visible)
        {
            UpdateRegionResizeNodePositions();
        }
    }

    private void UpdateRegionResizeNodePositions()
    {
        Rect selection = _regionOverlay.SelectionRectangle;
        if (!RegionSelectionOverlay.IsValid(selection))
        {
            return;
        }

        foreach ((SelectionResizeNodeKind node, Border control) in _regionResizeNodes)
        {
            SelectionResizeNode.SetPosition(control, SelectionResizeNode.GetPosition(selection, node));
        }
    }

    private async void OnOpened(object? sender, EventArgs e)
    {
        if (_openStarted)
        {
            return;
        }

        await OpenCaptureAsync();
    }

    private async Task OpenCaptureAsync()
    {
        if (_openStarted || _closing || _request == null || _viewModel == null)
        {
            if (_request == null || _viewModel == null)
            {
                CancelCapture();
            }

            return;
        }

        _openStarted = true;
        int generation = _captureGeneration;
        CancellationToken token = _captureCts?.Token ?? CancellationToken.None;

        try
        {
            // On a reused window OnLoaded may not run again, so attach the new
            // view model explicitly before loading the screenshot.
            _editorWorkspace.SetWorkspaceViewModel(_viewModel);
            ApplyPixelSize();
            Helpers.EnsureWindowPosition(this, _request.ScreenBounds.X, _request.ScreenBounds.Y);
            UpdatePixelTransforms();
            _editorWorkspace.ConfigureForFullscreenWorkspace();
            _workspaceInitialized = true;
            _editorWorkspace.LoadWorkspaceImage(_request.Screenshot);
            _workspaceOwnsScreenshot = true;

            if (_request.CursorBitmap != null)
            {
                _editorWorkspace.InsertWorkspaceImageAnnotation(
                    _request.CursorBitmap,
                    new Point(_request.CursorPosition.X, _request.CursorPosition.Y));
                _cursorBitmapInserted = true;
            }

            // Every capture starts in region-selection mode. A previous
            // annotation capture left the input surface non-hit-testable and
            // the editor canvas active, so restore the region tool explicitly.
            ActivateRegionTool();

            Activate();
            Focus();
            _regionInputSurface.Focus();

            DrawingPoint cursorPosition = CaptureHelpers.GetCursorPosition();
            _lastPointerPoint = ClampPoint(new Point(
                cursorPosition.X - _request.ScreenBounds.X,
                cursorPosition.Y - _request.ScreenBounds.Y));
            UpdateToolbarPosition(new PixelPoint(cursorPosition.X, cursorPosition.Y));
            UpdateHud(_lastPointerPoint);

            _ = LoadWindowRegionsAsync(generation, token);

            int inputDelay = Math.Max(0, RegionCaptureOptions.InputDelay);
            if (inputDelay > 0)
            {
                await Task.Delay(inputDelay, token);
            }

            if (!token.IsCancellationRequested && generation == _captureGeneration && !_closing)
            {
                _keyboardInputEnabled = true;
            }
        }
        catch (OperationCanceledException)
        {
        }
        catch (Exception ex)
        {
            _startupException = ex;
            CancelCapture();
        }
    }

    private async Task LoadWindowRegionsAsync(int generation, CancellationToken token)
    {
        if (_request == null || !_request.RegionCaptureOptions.DetectWindows)
        {
            return;
        }

        try
        {
            IntPtr ignoredHandle = TryGetPlatformHandle()?.Handle ?? IntPtr.Zero;
            WindowsRectangleList windows = new WindowsRectangleList
            {
                IncludeChildWindows = _request.RegionCaptureOptions.DetectControls,
                Timeout = 5000
            };

            if (ignoredHandle != IntPtr.Zero)
            {
                windows.IgnoreHandleList.Add(ignoredHandle);
            }

            IReadOnlyList<SimpleWindowInfo> result = await Task.Run(windows.GetWindowInfoList);

            if (token.IsCancellationRequested || generation != _captureGeneration || _closing)
            {
                return;
            }

            _windows = result;
            PrebuildUiaForCursorWindow();
            UpdateHover(_lastPointerPoint);
        }
        catch (Exception ex)
        {
            DebugHelper.WriteException(ex);
        }
    }

    /// <summary>
    /// Starts the UIA control-list build for the window under the cursor as soon
    /// as the native window list is ready, so the first hover can already use
    /// control-level hit-testing instead of showing a window-sized fallback.
    /// </summary>
    private void PrebuildUiaForCursorWindow()
    {
        if (_request?.RegionCaptureOptions.DetectControls != true)
        {
            return;
        }

        DrawingPoint cursor = CaptureHelpers.GetCursorPosition();
        SimpleWindowInfo? candidate = _windows.FirstOrDefault(window =>
            ContainsPoint(window.Rectangle, cursor.X, cursor.Y));

        if (candidate == null)
        {
            return;
        }

        SimpleWindowInfo? topLevel = candidate.IsWindow
            ? candidate
            : _windows.FirstOrDefault(window => window.IsWindow && window.Handle == candidate.Handle);

        if (topLevel == null)
        {
            return;
        }

        // Keep the title bar as the classic whole-window hover; only prebuild
        // when the cursor is inside the client area.
        if (!IsPointInClientArea(topLevel, cursor.X, cursor.Y))
        {
            return;
        }

        RequestUiaControlList(topLevel);
    }

    private void OnViewModelPropertyChanged(object? sender, PropertyChangedEventArgs e)
    {
        if (e.PropertyName == nameof(MainViewModel.ActiveTool))
        {
            ActivateAnnotationTool();
        }
    }

    private void OnAnnotationToolSelected(object? sender, EditorTool tool)
    {
        ActivateAnnotationTool();
    }

    private void OnRegionToolClick(object? sender, RoutedEventArgs e)
    {
        ActivateRegionTool();
        e.Handled = true;
    }

    private void ActivateRegionTool()
    {
        _regionToolActive = true;
        _regionInputSurface.IsVisible = true;
        _regionInputSurface.IsHitTestVisible = true;
        _regionOverlay.IsVisible = true;
        _regionOverlay.ShowCursorCrosshair = _request?.RegionCaptureOptions.ShowScreenCrosshair == true;
        SetRegionResizeNodesVisible(!IsQuickCapture && HasValidSelection());
        _regionToolButton.Classes.Set("active", true);
        _viewModel?.SetHostToolbarToolsActive(false);
        _annotationToolbar.ShowToolOptions = false;
        _editorWorkspace.CancelActiveInteractionOrSelection();
        _regionInputSurface.Cursor = CursorAssetLoader.GetCrosshairCursor(Math.Max(1, RenderScaling));
        bool showMagnifier = _request?.RegionCaptureOptions.ShowMagnifier == true;
        bool showInfo = _request?.RegionCaptureOptions.ShowInfo == true;
        _magnifierView.IsVisible = showMagnifier;
        _pointerInfoPanel.IsVisible = showInfo;
        _magnifierPanel.IsVisible = showMagnifier || showInfo;
        UpdateHover(_lastPointerPoint);
        UpdateHud(_lastPointerPoint);
        _regionInputSurface.Focus();
    }

    private void ActivateAnnotationTool()
    {
        if (_request?.EnableAnnotations != true)
        {
            return;
        }

        CancelAllUiaCacheBuilds();
        CancelPressUia();
        _regionToolActive = false;
        SetInteraction(RegionInteraction.None);
        bool showSelection = !IsQuickCapture && HasAnyRegion();
        _regionInputSurface.IsVisible = showSelection;
        _regionInputSurface.IsHitTestVisible = false;
        _regionOverlay.IsVisible = showSelection;
        _regionOverlay.ShowCursorCrosshair = false;
        SetRegionResizeNodesVisible(false);
        _regionOverlay.HoverRectangle = default;
        _hoverCandidate = null;
        _regionToolButton.Classes.Set("active", false);
        _viewModel?.SetHostToolbarToolsActive(true);
        _annotationToolbar.ShowToolOptions = true;
        _magnifierPanel.IsVisible = false;
        _selectionInfoPanel.IsVisible = false;
        _editorWorkspace.Focus();
    }

    private void OnRegionPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (_closing || _request == null || !_regionToolActive)
        {
            return;
        }

        Point point = ClampPoint(e.GetPosition(_regionInputSurface));
        _lastPointerPoint = point;
        PointerPointProperties properties = e.GetCurrentPoint(_regionInputSurface).Properties;

        if (TryCancelRegionCreation(e, point))
        {
            return;
        }

        if (properties.PointerUpdateKind == PointerUpdateKind.RightButtonPressed)
        {
            e.Handled = true;
            return;
        }

        if (properties.IsMiddleButtonPressed)
        {
            RunCaptureAction(_request.RegionCaptureOptions.RegionCaptureActionMiddleClick);
            e.Handled = true;
            return;
        }

        if (properties.IsXButton1Pressed)
        {
            RunCaptureAction(_request.RegionCaptureOptions.RegionCaptureActionX1Click);
            e.Handled = true;
            return;
        }

        if (properties.IsXButton2Pressed)
        {
            RunCaptureAction(_request.RegionCaptureOptions.RegionCaptureActionX2Click);
            e.Handled = true;
            return;
        }

        if (properties.PointerUpdateKind != PointerUpdateKind.LeftButtonPressed)
        {
            return;
        }

        if (e.ClickCount >= 2 && IsPointInAnyRegion(point))
        {
            CompleteSelection();
            e.Handled = true;
            return;
        }

        // A very fast click can happen before the background UIA list is ready.
        // Use the cache when possible, otherwise do one short best-effort query
        // at press time so the click still selects the component under the cursor.
        StartPressUiaForHover(point);

        _pressPoint = point;
        _interactionStartRectangle = _regionOverlay.SelectionRectangle;
        _resizeNode = SelectionResizeNode.TryGetKind((e.Source as Control)?.Tag, out SelectionResizeNodeKind resizeNode)
            ? resizeNode
            : null;

        if (_resizeNode.HasValue)
        {
            SetInteraction(RegionInteraction.Resizing);
        }
        else if (HasValidSelection() && _regionOverlay.SelectionRectangle.Contains(point))
        {
            SetInteraction(RegionInteraction.Moving);
        }
        else if (FindRegionAt(point) is int regionIndex and >= 0)
        {
            // Multi region mode: pressing an added region makes it the one being edited.
            Rect region = _regions[regionIndex];
            _regions.RemoveAt(regionIndex);
            AddSelectionToRegions();
            _regionOverlay.Regions = [.. _regions];
            SetSelection(region, null);
            _interactionStartRectangle = region;
            SetInteraction(RegionInteraction.Moving);
        }
        else if (RegionSelectionOverlay.IsValid(_regionOverlay.HoverRectangle))
        {
            AddSelectionToRegions();
            SetSelection(_regionOverlay.HoverRectangle, _hoverCandidate);
            _interactionStartRectangle = _regionOverlay.SelectionRectangle;
            SetInteraction(RegionInteraction.PendingHover);
        }
        else
        {
            AddSelectionToRegions();
            SetSelection(default, null);
            SetInteraction(RegionInteraction.Creating);
        }

        if (_interaction is RegionInteraction.Creating or RegionInteraction.PendingHover)
        {
            _lastCreationPoint = point;
            _isMovingSelectionDuringCreation = false;
            _wasControlHeldDuringCreation = e.KeyModifiers.HasFlag(KeyModifiers.Control);
        }

        SetRegionResizeNodesVisible(false);
        if (_interaction is RegionInteraction.Moving or RegionInteraction.Resizing)
        {
            _regionInputSurface.Cursor = CursorAssetLoader.GetClosedHandCursor(Math.Max(1, RenderScaling));
        }
        e.Pointer.Capture(_regionInputSurface);
        e.Handled = true;
    }

    private void OnRegionPointerMoved(object? sender, PointerEventArgs e)
    {
        if (_closing || _request == null || !_regionToolActive)
        {
            return;
        }

        Point point = ClampPoint(e.GetPosition(_regionInputSurface));
        _lastPointerPoint = point;

        if (TryCancelRegionCreation(e, point))
        {
            return;
        }

        if (TryHandleRightButtonRelease(e))
        {
            return;
        }

        UpdateHud(point);

        switch (_interaction)
        {
            case RegionInteraction.None:
                UpdateHover(point);
                break;
            case RegionInteraction.PendingHover:
                if (Distance(_pressPoint, point) >= 4)
                {
                    // A real drag wins over the pending click-to-select query.
                    CancelPressUia();
                    SetInteraction(RegionInteraction.Creating);
                    _selectedCandidate = null;
                    SetSelection(default, null);
                    UpdateSelectionDuringCreation(point, e.KeyModifiers);
                }
                break;
            case RegionInteraction.Creating:
                UpdateSelectionDuringCreation(point, e.KeyModifiers);
                break;
            case RegionInteraction.Moving:
                MoveSelection(point.X - _pressPoint.X, point.Y - _pressPoint.Y, _interactionStartRectangle);
                break;
            case RegionInteraction.Resizing:
                ResizeSelection(point);
                break;
        }

        e.Handled = true;
    }

    private async void OnRegionPointerReleased(object? sender, PointerReleasedEventArgs e)
    {
        if (_closing || _request == null || !_regionToolActive)
        {
            return;
        }

        Point point = ClampPoint(e.GetPosition(_regionInputSurface));
        _lastPointerPoint = point;

        if (TryCancelRegionCreation(e, point))
        {
            return;
        }

        PointerPointProperties properties = e.GetCurrentPoint(_regionInputSurface).Properties;
        PointerUpdateKind updateKind = properties.PointerUpdateKind;
        if (TryHandleRightButtonRelease(e))
        {
            return;
        }

        if (_interaction == RegionInteraction.None)
        {
            if (updateKind == PointerUpdateKind.LeftButtonReleased && !properties.IsRightButtonPressed)
            {
                _suppressNextRightButtonReleaseAction = false;
            }

            return;
        }

        if (updateKind != PointerUpdateKind.LeftButtonReleased)
        {
            return;
        }

        e.Handled = true;

        // Click-to-select: if the press started a best-effort UIA query, wait a
        // short time for the component under the press point. A real drag never
        // reaches this path because it switches to Creating on the first move.
        if (_interaction == RegionInteraction.PendingHover)
        {
            SimpleWindowInfo? fallback = _pressUiaFallback;
            int generation = _captureGeneration;
            SimpleWindowInfo? pressControl = await WaitForPressUiaAsync();
            CancelPressUia();

            if (_closing || _request == null || generation != _captureGeneration)
            {
                return;
            }

            if (pressControl != null)
            {
                SetSelectionFromScreen(pressControl.Rectangle, pressControl);
            }
            else if (fallback != null)
            {
                SetSelectionFromScreen(fallback.Rectangle, fallback);
            }
        }

        e.Pointer.Capture(null);
        SetInteraction(RegionInteraction.None);
        _resizeNode = null;
        _regionInputSurface.Cursor = CursorAssetLoader.GetCrosshairCursor(Math.Max(1, RenderScaling));
        ResetCreationModifiers();

        Rect selection = _regionOverlay.SelectionRectangle;
        if (selection.Width < RegionCaptureOptions.MinimumSize || selection.Height < RegionCaptureOptions.MinimumSize)
        {
            if (RegionSelectionOverlay.IsValid(_regionOverlay.HoverRectangle))
            {
                SetSelection(_regionOverlay.HoverRectangle, _hoverCandidate);
            }
            else
            {
                ClearSelection();
            }
        }

        if (HasValidSelection() && IsQuickCapture)
        {
            Complete(_regionOverlay.SelectionRectangle);
        }
        else
        {
            SetRegionResizeNodesVisible(HasValidSelection());
            UpdateHover(_lastPointerPoint);
            UpdateHud(_lastPointerPoint);
        }

        e.Handled = true;
    }

    private bool TryCancelRegionCreation(PointerEventArgs e, Point point)
    {
        PointerUpdateKind updateKind = e.GetCurrentPoint(_regionInputSurface).Properties.PointerUpdateKind;
        if (updateKind is not PointerUpdateKind.RightButtonPressed and not PointerUpdateKind.RightButtonReleased ||
            _interaction is not (RegionInteraction.Creating or RegionInteraction.PendingHover))
        {
            return false;
        }

        _suppressNextRightButtonReleaseAction = updateKind == PointerUpdateKind.RightButtonPressed;
        e.Pointer.Capture(null);
        ClearSelection();
        UpdateHud(point);
        e.Handled = true;
        return true;
    }

    private bool TryHandleRightButtonRelease(PointerEventArgs e)
    {
        if (e.GetCurrentPoint(_regionInputSurface).Properties.PointerUpdateKind != PointerUpdateKind.RightButtonReleased)
        {
            return false;
        }

        if (_suppressNextRightButtonReleaseAction)
        {
            _suppressNextRightButtonReleaseAction = false;
        }
        else if (_request != null)
        {
            RunCaptureAction(_request.RegionCaptureOptions.RegionCaptureActionRightClick);
        }

        e.Handled = true;
        return true;
    }

    private void OnRegionPointerWheelChanged(object? sender, PointerWheelEventArgs e)
    {
        if (_request == null || !_regionToolActive)
        {
            return;
        }

        // ShareX 21: wheel up shows more source pixels (larger magnifier),
        // wheel down shows fewer, and the magnifier hides at the minimum.
        if (e.Delta.Y > 0)
        {
            _request.RegionCaptureOptions.MagnifierPixelCount = NormalizeMagnifierPixelCount(
                _request.RegionCaptureOptions.MagnifierPixelCount + 2);
            _request.RegionCaptureOptions.ShowMagnifier = true;
        }
        else if (e.Delta.Y < 0)
        {
            int count = NormalizeMagnifierPixelCount(
                _request.RegionCaptureOptions.MagnifierPixelCount - 2);

            if (count <= RegionCaptureOptions.MagnifierPixelCountMinimum)
            {
                count = RegionCaptureOptions.MagnifierPixelCountMinimum;
                _request.RegionCaptureOptions.ShowMagnifier = false;
            }
            else
            {
                _request.RegionCaptureOptions.ShowMagnifier = true;
            }

            _request.RegionCaptureOptions.MagnifierPixelCount = count;
        }

        RecreateMagnifierBitmap();
        UpdateHud(_lastPointerPoint);
        e.Handled = true;
    }

    private void UpdateToolbarPosition(PixelPoint desktopPoint)
    {
        if (_request == null)
        {
            return;
        }

        double scale = GetToolbarScale();
        DrawingPoint saved = _request.RegionCaptureOptions.ToolbarPosition;
        if (!saved.IsEmpty)
        {
            PixelPoint savedPoint = new(saved.X, saved.Y);
            if (Screens.All.Any(screen => screen.Bounds.Contains(savedPoint)))
            {
                SetCaptureToolbarAnchor(
                    (saved.X - _request.ScreenBounds.X) / scale,
                    (saved.Y - _request.ScreenBounds.Y) / scale);
                return;
            }
        }

        Screen? screen = Screens.ScreenFromPoint(desktopPoint);
        if (screen == null)
        {
            return;
        }

        double monitorCenterX = screen.Bounds.X - _request.ScreenBounds.X + screen.Bounds.Width / 2d;
        double monitorTop = screen.Bounds.Y - _request.ScreenBounds.Y;
        SetCaptureToolbarAnchor(monitorCenterX / scale, monitorTop / scale);
    }

    private double GetToolbarScale()
    {
        return double.IsFinite(RenderScaling) && RenderScaling > 0 ? RenderScaling : 1;
    }

    /// <summary>The toolbar is anchored by its top centre so it stays put when the options row changes its width.</summary>
    private void SetCaptureToolbarAnchor(double centerX, double top)
    {
        _captureToolbarCenterX = centerX;
        _captureToolbarTop = top;
        _positionedCaptureToolbarSize = default;
        PositionCaptureToolbar();
    }

    private void OnCaptureToolbarLayoutUpdated(object? sender, EventArgs e)
    {
        PositionCaptureToolbar();
    }

    private void PositionCaptureToolbar()
    {
        if (!double.IsFinite(_captureToolbarCenterX) || !double.IsFinite(_captureToolbarTop))
        {
            return;
        }

        double toolbarWidth = _captureToolbar.Bounds.Width > 0
            ? _captureToolbar.Bounds.Width
            : _captureToolbar.DesiredSize.Width;
        double toolbarHeight = _captureToolbar.Bounds.Height > 0
            ? _captureToolbar.Bounds.Height
            : _captureToolbar.DesiredSize.Height;
        if (!double.IsFinite(toolbarWidth) || toolbarWidth <= 0 ||
            (Math.Abs(toolbarWidth - _positionedCaptureToolbarSize.Width) < 0.01 &&
             Math.Abs(toolbarHeight - _positionedCaptureToolbarSize.Height) < 0.01))
        {
            return;
        }

        _positionedCaptureToolbarSize = new Size(toolbarWidth, toolbarHeight);
        double maxLeft = Math.Max(0, ClientSize.Width - toolbarWidth);
        double maxTop = Math.Max(0, ClientSize.Height - toolbarHeight);
        AvaloniaCanvas.SetLeft(_captureToolbar, Math.Clamp(_captureToolbarCenterX - toolbarWidth / 2d, 0, maxLeft));
        AvaloniaCanvas.SetTop(_captureToolbar, Math.Clamp(_captureToolbarTop, 0, maxTop));
    }

    private void OnToolbarDragHandlePointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (sender is not Control handle || _request == null ||
            !e.GetCurrentPoint(handle).Properties.IsLeftButtonPressed)
        {
            return;
        }

        e.Handled = true;

        if (e.ClickCount >= 2)
        {
            _draggingCaptureToolbar = false;
            _request.RegionCaptureOptions.ToolbarPosition = DrawingPoint.Empty;
            DrawingPoint cursorPosition = CaptureHelpers.GetCursorPosition();
            UpdateToolbarPosition(new PixelPoint(cursorPosition.X, cursorPosition.Y));
            return;
        }

        // Start from where the toolbar is drawn, which may be clamped inside the window.
        double left = AvaloniaCanvas.GetLeft(_captureToolbar);
        double top = AvaloniaCanvas.GetTop(_captureToolbar);
        if (!double.IsFinite(left) || !double.IsFinite(top))
        {
            return;
        }

        _captureToolbarCenterX = left + _captureToolbar.Bounds.Width / 2d;
        _captureToolbarTop = top;

        Point pointer = e.GetPosition(this);
        _captureToolbarDragOffset = new Point(pointer.X - _captureToolbarCenterX, pointer.Y - _captureToolbarTop);
        _draggingCaptureToolbar = true;
        e.Pointer.Capture(handle);
    }

    private void OnToolbarDragHandlePointerMoved(object? sender, PointerEventArgs e)
    {
        if (!_draggingCaptureToolbar)
        {
            return;
        }

        Point pointer = e.GetPosition(this);
        SetCaptureToolbarAnchor(pointer.X - _captureToolbarDragOffset.X, pointer.Y - _captureToolbarDragOffset.Y);
        e.Handled = true;
    }

    private void OnToolbarDragHandlePointerReleased(object? sender, PointerReleasedEventArgs e)
    {
        if (!_draggingCaptureToolbar)
        {
            return;
        }

        e.Pointer.Capture(null);
        EndToolbarDrag();
        e.Handled = true;
    }

    private void OnToolbarDragHandlePointerCaptureLost(object? sender, PointerCaptureLostEventArgs e)
    {
        EndToolbarDrag();
    }

    private void EndToolbarDrag()
    {
        if (!_draggingCaptureToolbar || _request == null)
        {
            return;
        }

        _draggingCaptureToolbar = false;

        // Save where the toolbar ended up after clamping, not where the pointer was released.
        double scale = GetToolbarScale();
        double centerX = AvaloniaCanvas.GetLeft(_captureToolbar) + _captureToolbar.Bounds.Width / 2d;
        double top = AvaloniaCanvas.GetTop(_captureToolbar);
        _captureToolbarCenterX = centerX;
        _captureToolbarTop = top;
        _request.RegionCaptureOptions.ToolbarPosition = new DrawingPoint(
            _request.ScreenBounds.X + (int)Math.Round(centerX * scale),
            _request.ScreenBounds.Y + (int)Math.Round(top * scale));
    }

    private void OnCaptureHostPointerPressed(object? sender, PointerPressedEventArgs e)
    {
        if (_regionToolActive || _closing || _request == null || !IsEditorWorkspaceSource(e.Source))
        {
            return;
        }

        PointerUpdateKind updateKind = e.GetCurrentPoint(_editorWorkspace).Properties.PointerUpdateKind;
        if (updateKind == PointerUpdateKind.MiddleButtonPressed)
        {
            if (_viewModel?.IsModalOpen == true || IsEditorNotificationSource(e.Source))
            {
                _annotationMiddleButtonPressed = false;
                return;
            }

            _annotationMiddleButtonPressed = true;
            e.Handled = true;
            RunAnnotationCaptureAction(
                _request.RegionCaptureOptions.RegionCaptureActionMiddleClick,
                e.GetPosition(_editorWorkspace));
            return;
        }

        if (updateKind == PointerUpdateKind.RightButtonPressed)
        {
            if (_viewModel?.IsModalOpen == true || IsEditorNotificationSource(e.Source))
            {
                _annotationRightButtonPressed = false;
                return;
            }

            _annotationRightButtonPressed = true;
            e.Handled = true;
        }
    }

    private void OnCaptureHostPointerMoved(object? sender, PointerEventArgs e)
    {
        if (!_annotationMiddleButtonPressed)
        {
            return;
        }

        if (!e.GetCurrentPoint(this).Properties.IsMiddleButtonPressed)
        {
            _annotationMiddleButtonPressed = false;
            return;
        }

        e.Handled = true;
    }

    private void OnCaptureHostPointerReleased(object? sender, PointerReleasedEventArgs e)
    {
        if (_annotationMiddleButtonPressed &&
            e.GetCurrentPoint(this).Properties.PointerUpdateKind == PointerUpdateKind.MiddleButtonReleased)
        {
            _annotationMiddleButtonPressed = false;
            e.Handled = true;
            return;
        }

        if (!_annotationRightButtonPressed || _regionToolActive || _closing || _request == null)
        {
            return;
        }

        if (e.GetCurrentPoint(_editorWorkspace).Properties.PointerUpdateKind != PointerUpdateKind.RightButtonReleased)
        {
            return;
        }

        _annotationRightButtonPressed = false;
        RunAnnotationCaptureAction(
            _request.RegionCaptureOptions.RegionCaptureActionRightClick,
            e.GetPosition(_editorWorkspace));
        e.Handled = true;
    }

    private bool IsEditorWorkspaceSource(object? source)
    {
        Visual? visual = source as Visual;
        while (visual != null)
        {
            if (ReferenceEquals(visual, _editorWorkspace))
            {
                return true;
            }

            visual = visual.GetVisualParent();
        }

        return false;
    }

    private static bool IsEditorNotificationSource(object? source)
    {
        Visual? visual = source as Visual;
        while (visual != null)
        {
            if (visual is Control { Name: "EditorNotificationHost" })
            {
                return true;
            }

            visual = visual.GetVisualParent();
        }

        return false;
    }

    private void RunAnnotationCaptureAction(RegionCaptureAction action, Point workspacePoint)
    {
        if (_request == null)
        {
            return;
        }

        if (action == RegionCaptureAction.RemoveShapeCancelCapture)
        {
            if (!_editorWorkspace.DeleteWorkspaceAnnotationAt(workspacePoint))
            {
                CancelCapture();
            }
        }
        else if (action == RegionCaptureAction.RemoveShape)
        {
            _editorWorkspace.DeleteWorkspaceAnnotationAt(workspacePoint);
        }
        else
        {
            RunCaptureAction(action);
        }
    }

    private void UpdateHover(Point imagePoint)
    {
        bool hoverBlocked = IsMultiRegionMode ? IsPointInAnyRegion(imagePoint) : HasValidSelection();
        if (_request == null || hoverBlocked || _interaction != RegionInteraction.None)
        {
            ClearHover();
            return;
        }

        double screenX = _request.ScreenBounds.X + Math.Round(imagePoint.X);
        double screenY = _request.ScreenBounds.Y + Math.Round(imagePoint.Y);
        SimpleWindowInfo? candidate = _windows.FirstOrDefault(window =>
            ContainsPoint(window.Rectangle, screenX, screenY));

        if (candidate == null)
        {
            ClearHover();
            return;
        }

        SimpleWindowInfo nativeCandidate = candidate;

        if (_request.RegionCaptureOptions.DetectControls)
        {
            // The native list also contains a client-area entry (IsWindow = false)
            // with the same handle as its top-level window. Treat that as the
            // top-level window too, otherwise the client-area entry would win the
            // FirstOrDefault lookup and UIA refinement would never run.
            SimpleWindowInfo? topLevel = candidate.IsWindow
                ? candidate
                : _windows.FirstOrDefault(window => window.IsWindow && window.Handle == candidate.Handle);

            // Do not let UIA highlight caption buttons or other non-client
            // chrome. The title bar should keep the classic whole-window hover.
            if (topLevel != null && !IsPointInClientArea(topLevel, screenX, screenY))
            {
                topLevel = null;
            }

            if (topLevel != null)
            {
                if (TryGetCachedHover(topLevel, nativeCandidate, (int)screenX, (int)screenY, out SimpleWindowInfo cached))
                {
                    candidate = cached;
                }
                else
                {
                    // Keep the native client-area/child rectangle visible
                    // immediately. TryGetCachedHover already started the background
                    // UIA list build, so a slow accessibility provider can never
                    // block the region input.
                    candidate = nativeCandidate;
                }
            }
        }

        ApplyHoverCandidate(candidate);
    }

    private void ApplyHoverCandidate(SimpleWindowInfo candidate)
    {
        if (_request == null)
        {
            ClearHover();
            return;
        }

        DrawingRectangle candidateRectangle = candidate.Rectangle;
        double candidateLeft = (double)candidateRectangle.X - _request.ScreenBounds.X;
        double candidateTop = (double)candidateRectangle.Y - _request.ScreenBounds.Y;
        double left = Math.Max(0, candidateLeft);
        double top = Math.Max(0, candidateTop);
        double right = Math.Min(_imageWidth, candidateLeft + candidateRectangle.Width);
        double bottom = Math.Min(_imageHeight, candidateTop + candidateRectangle.Height);
        Rect hover = right > left && bottom > top
            ? new Rect(left, top, right - left, bottom - top)
            : default;

        _hoverCandidate = RegionSelectionOverlay.IsValid(hover) ? candidate : null;
        _regionOverlay.HoverRectangle = hover;
        UpdateSelectionInfo();
    }

    private void ClearHover()
    {
        _hoverCandidate = null;
        _regionOverlay.HoverRectangle = default;
        UpdateSelectionInfo();
    }

    private bool TryGetCachedHover(SimpleWindowInfo topLevel, SimpleWindowInfo fallback, int screenX, int screenY, out SimpleWindowInfo candidate)
    {
        candidate = fallback;

        if (_uiaControlLists.TryGetValue(topLevel.Handle, out UiAutomationControlList? list))
        {
            candidate = list.FindControl(topLevel, new DrawingPoint(screenX, screenY)) ?? fallback;
            return true;
        }

        // ShareX 21 prepared its window/control list once per capture. Build the
        // UIA equivalent for this window in the background on first hover; until
        // it is ready the native client/window rectangle is shown immediately.
        RequestUiaControlList(topLevel);
        return false;
    }

    private void RequestUiaControlList(SimpleWindowInfo topLevel)
    {
        IntPtr handle = topLevel.Handle;
        ExpireStaleUiaCacheBuilds();

        if (_uiaControlLists.ContainsKey(handle) ||
            _uiaCacheFailed.Contains(handle) ||
            _uiaCacheBuilds.ContainsKey(handle))
        {
            return;
        }

        if (_uiaCacheBuilds.Count >= MaxConcurrentUiaCacheBuilds)
        {
            return;
        }

        UiaCacheBuildState state = new() { Generation = _captureGeneration };
        _uiaCacheBuilds[handle] = state;
        CancellationToken token = state.Cts.Token;

        // Do not capture 'this' in the background task: a hung UIA provider
        // would otherwise keep the capture window and its full-screen screenshot
        // alive after the overlay has closed.
        WeakReference<RegionCaptureWindow> weakWindow = new(this);

        _ = Task.Run(() =>
        {
            UiAutomationControlList? list = null;

            try
            {
                list = UiAutomationControlDetector.BuildControlList(topLevel, token);
            }
            catch (OperationCanceledException)
            {
            }
            catch (Exception e)
            {
                DebugHelper.WriteException(e);
            }
            finally
            {
                try
                {
                    Dispatcher.UIThread.Post(() =>
                    {
                        try
                        {
                            if (weakWindow.TryGetTarget(out RegionCaptureWindow? window))
                            {
                                window.CompleteUiaControlListBuild(handle, state, list);
                            }
                            else
                            {
                                state.Cts.Dispose();
                            }
                        }
                        catch (Exception e)
                        {
                            DebugHelper.WriteException(e);
                        }
                    });
                }
                catch (Exception e)
                {
                    DebugHelper.WriteException(e);
                    state.Cts.Dispose();
                }
            }
        });
    }

    private void CompleteUiaControlListBuild(
        IntPtr handle,
        UiaCacheBuildState state,
        UiAutomationControlList? list)
    {
        if (_uiaCacheBuilds.TryGetValue(handle, out UiaCacheBuildState? current) &&
            ReferenceEquals(current, state))
        {
            _uiaCacheBuilds.Remove(handle);
        }

        bool canceled = state.Cts.IsCancellationRequested;
        state.Cts.Dispose();

        if (_closing || _request == null || state.Generation != _captureGeneration)
        {
            return;
        }

        if (list == null)
        {
            if (!canceled)
            {
                // A provider that failed or hung should not be queried on every
                // pointer move. Keep the native client/window fallback instead.
                _uiaCacheFailed.Add(handle);
            }

            return;
        }

        _uiaCacheFailed.Remove(handle);
        _uiaControlLists[handle] = list;
        ApplyUiaControlList(handle, list);
    }

    private void ExpireStaleUiaCacheBuilds()
    {
        if (_uiaCacheBuilds.Count == 0)
        {
            return;
        }

        long now = Environment.TickCount64;
        List<IntPtr>? expired = null;

        foreach ((IntPtr handle, UiaCacheBuildState state) in _uiaCacheBuilds)
        {
            if (now - state.StartedTicks < UiaCacheBuildTimeout.TotalMilliseconds)
            {
                continue;
            }

            expired ??= [];
            expired.Add(handle);
        }

        if (expired == null)
        {
            return;
        }

        foreach (IntPtr handle in expired)
        {
            if (_uiaCacheBuilds.Remove(handle, out UiaCacheBuildState? state))
            {
                try
                {
                    state.Cts.Cancel();
                }
                catch (ObjectDisposedException)
                {
                }

                _uiaCacheFailed.Add(handle);
            }
        }
    }

    private void ApplyUiaControlList(IntPtr handle, UiAutomationControlList list)
    {
        if (_closing || _request == null || !_regionToolActive || _interaction != RegionInteraction.None)
        {
            return;
        }

        bool hoverBlocked = IsMultiRegionMode ? IsPointInAnyRegion(_lastPointerPoint) : HasValidSelection();
        if (hoverBlocked)
        {
            return;
        }

        double screenX = _request.ScreenBounds.X + Math.Round(_lastPointerPoint.X);
        double screenY = _request.ScreenBounds.Y + Math.Round(_lastPointerPoint.Y);

        SimpleWindowInfo? current = _windows.FirstOrDefault(window =>
            ContainsPoint(window.Rectangle, screenX, screenY));
        SimpleWindowInfo? currentTopLevel = current == null
            ? null
            : current.IsWindow
                ? current
                : _windows.FirstOrDefault(window => window.IsWindow && window.Handle == current.Handle);

        if (currentTopLevel == null ||
            currentTopLevel.Handle != handle ||
            !ContainsPoint(currentTopLevel.Rectangle, screenX, screenY) ||
            !IsPointInClientArea(currentTopLevel, screenX, screenY))
        {
            return;
        }

        SimpleWindowInfo? control = list.FindControl(currentTopLevel, new DrawingPoint((int)screenX, (int)screenY));
        ApplyHoverCandidate(control ?? current ?? currentTopLevel);
    }

    private void StartPressUiaForHover(Point point)
    {
        if (_request == null ||
            !_request.RegionCaptureOptions.DetectControls ||
            _hoverCandidate == null)
        {
            return;
        }

        SimpleWindowInfo fallback = _hoverCandidate;
        SimpleWindowInfo? topLevel = fallback.IsWindow
            ? fallback
            : _windows.FirstOrDefault(window => window.IsWindow && window.Handle == fallback.Handle);

        if (topLevel == null)
        {
            return;
        }

        double screenX = _request.ScreenBounds.X + Math.Round(point.X);
        double screenY = _request.ScreenBounds.Y + Math.Round(point.Y);

        if (!ContainsPoint(topLevel.Rectangle, screenX, screenY) ||
            !IsPointInClientArea(topLevel, screenX, screenY))
        {
            return;
        }

        if (_uiaControlLists.TryGetValue(topLevel.Handle, out UiAutomationControlList? list))
        {
            SimpleWindowInfo? control = list.FindControl(topLevel, new DrawingPoint((int)screenX, (int)screenY));

            if (control != null)
            {
                ApplyHoverCandidate(control);
                return;
            }

            if (list.IsComplete)
            {
                return;
            }
        }

        StartPressUia(topLevel, fallback, (int)screenX, (int)screenY);
    }

    private void StartPressUia(SimpleWindowInfo topLevel, SimpleWindowInfo fallback, int screenX, int screenY)
    {
        CancelPressUia();

        CancellationTokenSource cts = new();
        _pressUiaCts = cts;
        _pressUiaFallback = fallback;

        _pressUiaTask = Task.Run(() =>
        {
            try
            {
                return UiAutomationControlDetector.FindControl(
                    topLevel,
                    new DrawingPoint(screenX, screenY),
                    cts.Token);
            }
            finally
            {
                cts.Dispose();

                if (ReferenceEquals(_pressUiaCts, cts))
                {
                    _pressUiaCts = null;
                }
            }
        });
    }

    private void CancelPressUia()
    {
        try
        {
            _pressUiaCts?.Cancel();
        }
        catch (ObjectDisposedException)
        {
        }

        _pressUiaCts = null;
        _pressUiaTask = null;
        _pressUiaFallback = null;
    }

    private async Task<SimpleWindowInfo?> WaitForPressUiaAsync()
    {
        Task<SimpleWindowInfo?>? task = _pressUiaTask;

        if (task == null)
        {
            return null;
        }

        Task completed = await Task.WhenAny(task, Task.Delay(300));

        if (completed == task)
        {
            try
            {
                return await task;
            }
            catch
            {
                return null;
            }
        }

        return null;
    }

    private void SetSelectionFromScreen(DrawingRectangle rectangle, SimpleWindowInfo candidate)
    {
        if (_request == null)
        {
            return;
        }

        SetSelection(new Rect(
            rectangle.X - _request.ScreenBounds.X,
            rectangle.Y - _request.ScreenBounds.Y,
            rectangle.Width,
            rectangle.Height), candidate);
    }

    private void CancelAllUiaCacheBuilds()
    {
        // Do not dispose the CTS here: a task that just started may still be
        // registering its cancellation callback. The completion callback
        // disposes each CTS after the build finishes.
        foreach (UiaCacheBuildState state in _uiaCacheBuilds.Values)
        {
            try
            {
                state.Cts.Cancel();
            }
            catch (ObjectDisposedException)
            {
            }
        }

        _uiaCacheBuilds.Clear();
    }

    private static bool ContainsPoint(DrawingRectangle rectangle, double x, double y)
    {
        return rectangle.Width > 0 && rectangle.Height > 0 &&
            x >= rectangle.X && y >= rectangle.Y &&
            x < (double)rectangle.X + rectangle.Width &&
            y < (double)rectangle.Y + rectangle.Height;
    }

    /// <summary>
    /// The native list contains a client-area entry for normal windows. If it
    /// exists, UIA is only allowed inside it so the title bar keeps the classic
    /// whole-window hover. Dialogs without a separate client entry are allowed.
    /// </summary>
    private bool IsPointInClientArea(SimpleWindowInfo topLevel, double x, double y)
    {
        SimpleWindowInfo? clientArea = _windows.FirstOrDefault(window =>
            !window.IsWindow &&
            window.Handle == topLevel.Handle &&
            window.Rectangle != topLevel.Rectangle);

        return clientArea == null || ContainsPoint(clientArea.Rectangle, x, y);
    }

    private void SetSelection(Rect rectangle, SimpleWindowInfo? candidate)
    {
        _regionOverlay.SelectionRectangle = RegionSelectionOverlay.Intersect(
            rectangle,
            new Rect(0, 0, GetImageSize().Width, GetImageSize().Height));
        _selectedCandidate = candidate;
        if (_regionResizeNodeCanvas.IsVisible)
        {
            UpdateRegionResizeNodePositions();
        }
        UpdateSelectionInfo();
    }

    private void SetInteraction(RegionInteraction interaction)
    {
        _interaction = interaction;
        _regionOverlay.IsSelectionPending = interaction == RegionInteraction.PendingHover;
        _regionOverlay.ShowHoverWithSelection = interaction == RegionInteraction.None && IsMultiRegionMode;
    }

    private void ClearSelection()
    {
        SetInteraction(RegionInteraction.None);
        ResetCreationModifiers();
        _selectedCandidate = null;
        _regionOverlay.SelectionRectangle = default;
        SetRegionResizeNodesVisible(false);
        _selectionInfoPanel.IsVisible = false;
        UpdateHover(_lastPointerPoint);
    }

    private void MoveSelection(double dx, double dy)
    {
        MoveSelection(dx, dy, _regionOverlay.SelectionRectangle);
    }

    private void MoveSelection(double dx, double dy, Rect source)
    {
        Size bounds = GetImageSize();
        double x = Math.Clamp(source.X + dx, 0, Math.Max(0, bounds.Width - source.Width));
        double y = Math.Clamp(source.Y + dy, 0, Math.Max(0, bounds.Height - source.Height));
        SetSelection(new Rect(x, y, source.Width, source.Height), null);
    }

    private void UpdateSelectionDuringCreation(Point point, KeyModifiers modifiers)
    {
        bool controlHeld = modifiers.HasFlag(KeyModifiers.Control);
        if (!controlHeld)
        {
            _isMovingSelectionDuringCreation = false;
        }
        else if (RegionSelectionOverlay.IsValid(_regionOverlay.SelectionRectangle) &&
            (_isMovingSelectionDuringCreation || !_wasControlHeldDuringCreation))
        {
            MoveSelectionDuringCreation(point);
            _isMovingSelectionDuringCreation = true;
            _lastCreationPoint = point;
            _wasControlHeldDuringCreation = true;
            return;
        }

        bool constrainToSquare = modifiers.HasFlag(KeyModifiers.Shift);
        SetSelection(CreateSelectionRectangle(_pressPoint, point, GetImageSize(), constrainToSquare), null);
        _lastCreationPoint = point;
        _wasControlHeldDuringCreation = controlHeld;
    }

    private void MoveSelectionDuringCreation(Point point)
    {
        Rect before = _regionOverlay.SelectionRectangle;
        MoveSelection(point.X - _lastCreationPoint.X, point.Y - _lastCreationPoint.Y, before);
        Rect after = _regionOverlay.SelectionRectangle;
        _pressPoint = ClampPoint(new Point(
            _pressPoint.X + after.X - before.X,
            _pressPoint.Y + after.Y - before.Y));
    }

    private static Rect CreateSelectionRectangle(Point first, Point second, Size bounds, bool constrainToSquare)
    {
        if (!constrainToSquare)
        {
            return RegionSelectionOverlay.CreatePixelRectangle(first, second, bounds);
        }

        double deltaX = second.X - first.X;
        double deltaY = second.Y - first.Y;
        double side = Math.Max(Math.Abs(deltaX), Math.Abs(deltaY));
        double availableWidth = deltaX < 0 ? first.X : bounds.Width - 1 - first.X;
        double availableHeight = deltaY < 0 ? first.Y : bounds.Height - 1 - first.Y;
        side = Math.Max(0, Math.Min(side, Math.Min(availableWidth, availableHeight)));

        Point constrained = new(
            first.X + (deltaX < 0 ? -side : side),
            first.Y + (deltaY < 0 ? -side : side));
        return RegionSelectionOverlay.CreatePixelRectangle(first, constrained, bounds);
    }

    private void ResetCreationModifiers()
    {
        _isMovingSelectionDuringCreation = false;
        _wasControlHeldDuringCreation = false;
    }

    private void ResizeSelection(Point point)
    {
        if (!_resizeNode.HasValue)
        {
            return;
        }

        Vector delta = point - _pressPoint;
        Rect resized = SelectionResizeNode.Resize(_regionOverlay.SelectionRectangle, _resizeNode.Value, delta);
        SetSelection(resized, null);
        _pressPoint = point;
    }

    private void UpdateHud(Point imagePoint)
    {
        if (_request == null)
        {
            return;
        }

        _regionOverlay.CursorPosition = imagePoint;

        bool showMagnifier = _request.RegionCaptureOptions.ShowMagnifier;
        bool showInfo = _request.RegionCaptureOptions.ShowInfo;

        if (showMagnifier || showInfo)
        {
            if (showMagnifier)
            {
                UpdateMagnifier(imagePoint);
            }

            _magnifierView.IsVisible = showMagnifier;
            _pointerInfoPanel.IsVisible = showInfo;
            _magnifierPanel.IsVisible = true;
            _pointerInfoText.Text = GetPointerInfoText(imagePoint);

            double scale = Math.Max(1, RenderScaling);
            Point pointer = new Point(imagePoint.X / scale, imagePoint.Y / scale);
            // ShareX 21 offsets the magnifier 10 px from the cursor and flips it
            // to the other side when it would leave the active screen.
            PositionPanelNearPointer(_magnifierPanel, pointer, 10, GetMonitorBounds(imagePoint));
            _magnifierPanel.InvalidateVisual();
        }
        else
        {
            _magnifierPanel.IsVisible = false;
        }

        UpdateSelectionInfo();
    }

    private string GetPointerInfoText(Point imagePoint)
    {
        if (_request == null)
        {
            return string.Empty;
        }

        int imageX = Math.Clamp((int)Math.Round(imagePoint.X), 0, _imageWidth - 1);
        int imageY = Math.Clamp((int)Math.Round(imagePoint.Y), 0, _imageHeight - 1);
        DrawingPoint screenPosition = new(
            _request.ScreenBounds.X + imageX,
            _request.ScreenBounds.Y + imageY);

        RegionCaptureOptions options = _request.RegionCaptureOptions;
        if (options.UseCustomInfoText)
        {
            SKColor pixel = _editorWorkspace.GetWorkspacePixel(imageX, imageY);
            DrawingColor color = DrawingColor.FromArgb(pixel.Alpha, pixel.Red, pixel.Green, pixel.Blue);

            if (!string.IsNullOrEmpty(options.CustomInfoText))
            {
                return CodeMenuEntryPixelInfo.Parse(options.CustomInfoText, color, screenPosition);
            }

            return $"RGB: {color.R}, {color.G}, {color.B}{Environment.NewLine}" +
                $"Hex: {ColorHelpers.ColorToHex(color)}{Environment.NewLine}" +
                $"X: {screenPosition.X} Y: {screenPosition.Y}";
        }

        return $"X: {screenPosition.X} Y: {screenPosition.Y}";
    }

    private unsafe void UpdateMagnifier(Point imagePoint)
    {
        if (_request == null)
        {
            return;
        }

        EnsureMagnifierBitmap();
        if (_magnifierBitmap == null)
        {
            return;
        }

        int count = _magnifierBitmap.PixelSize.Width;
        int radius = count / 2;
        int centerX = (int)Math.Round(imagePoint.X);
        int centerY = (int)Math.Round(imagePoint.Y);

        using ILockedFramebuffer framebuffer = _magnifierBitmap.Lock();
        byte* destination = (byte*)framebuffer.Address;

        for (int y = 0; y < count; y++)
        {
            byte* row = destination + y * framebuffer.RowBytes;
            int sourceY = Math.Clamp(centerY + y - radius, 0, _imageHeight - 1);

            for (int x = 0; x < count; x++)
            {
                int sourceX = Math.Clamp(centerX + x - radius, 0, _imageWidth - 1);
                SKColor color = _editorWorkspace.GetWorkspacePixel(sourceX, sourceY);
                int offset = x * 4;
                row[offset] = color.Blue;
                row[offset + 1] = color.Green;
                row[offset + 2] = color.Red;
                row[offset + 3] = color.Alpha;
            }
        }
    }

    private void EnsureMagnifierBitmap()
    {
        if (_request == null)
        {
            return;
        }

        int count = NormalizeMagnifierPixelCount(_request.RegionCaptureOptions.MagnifierPixelCount);

        if (_magnifierBitmap?.PixelSize == new PixelSize(count, count))
        {
            return;
        }

        RecreateMagnifierBitmap(count);
    }

    private void RecreateMagnifierBitmap(int? requestedCount = null)
    {
        if (_request == null)
        {
            return;
        }

        int count = NormalizeMagnifierPixelCount(requestedCount ?? _request.RegionCaptureOptions.MagnifierPixelCount);
        _request.RegionCaptureOptions.MagnifierPixelCount = count;

        if (_magnifierBitmap?.PixelSize == new PixelSize(count, count))
        {
            _magnifierPixelGrid.PixelCount = count;
            return;
        }

        _magnifierBitmap?.Dispose();
        _magnifierBitmap = new WriteableBitmap(
            new PixelSize(count, count),
            new Vector(96, 96),
            PixelFormat.Bgra8888,
            AlphaFormat.Premul);
        _magnifierImage.Source = _magnifierBitmap;
        _magnifierPixelGrid.PixelCount = count;
    }

    private int NormalizeMagnifierPixelCount(int requestedCount)
    {
        double scale = double.IsFinite(RenderScaling) && RenderScaling > 0 ? RenderScaling : 1;
        int magnifierSize = Math.Clamp(_request?.RegionCaptureOptions.MagnifierSize ?? RegionCaptureOptions.MagnifierSizeMinimum,
            RegionCaptureOptions.MagnifierSizeMinimum,
            RegionCaptureOptions.MagnifierSizeMaximum);
        int sizeLimitedMaximum = (int)Math.Floor(
            magnifierSize * scale / RegionCaptureOptions.MagnifierPixelSizeMinimum);
        int maximum = Math.Clamp(
            sizeLimitedMaximum,
            RegionCaptureOptions.MagnifierPixelCountMinimum,
            RegionCaptureOptions.MagnifierPixelCountMaximum);

        if ((maximum & 1) == 0)
        {
            maximum--;
        }

        int count = Math.Clamp(requestedCount, RegionCaptureOptions.MagnifierPixelCountMinimum, maximum);
        if ((count & 1) == 0)
        {
            count = count < maximum ? count + 1 : count - 1;
        }

        return count;
    }

    private void UpdateSelectionInfo()
    {
        if (_request == null || _request.RegionCaptureOptions.ShowInfo != true)
        {
            _selectionInfoPanel.IsVisible = false;
            return;
        }

        // ShareX 21 showed the position/size label for the hovered area as well
        // as for the selected area. Keep the modern Stohs panel styling but use
        // the same X/Y/W/H text and above-left placement.
        Rect areaRectangle = _regionOverlay.SelectionRectangle;

        if (!RegionSelectionOverlay.IsValid(areaRectangle))
        {
            areaRectangle = _regionOverlay.HoverRectangle;
        }

        if (!RegionSelectionOverlay.IsValid(areaRectangle))
        {
            _selectionInfoPanel.IsVisible = false;
            return;
        }

        // ShareX 21 reports the area in client (virtual-desktop-relative)
        // coordinates; the Stohs overlay image uses the same origin.
        int x = (int)Math.Round(areaRectangle.X);
        int y = (int)Math.Round(areaRectangle.Y);
        int width = Math.Max(1, (int)Math.Round(areaRectangle.Width));
        int height = Math.Max(1, (int)Math.Round(areaRectangle.Height));
        _selectionInfoText.Text = $"X: {x} Y: {y} W: {width} H: {height}";
        _selectionInfoPanel.IsVisible = true;

        double scale = Math.Max(1, RenderScaling);
        double panelWidth = _selectionInfoPanel.Bounds.Width > 0 ? _selectionInfoPanel.Bounds.Width : 175;
        double panelHeight = _selectionInfoPanel.Bounds.Height > 0 ? _selectionInfoPanel.Bounds.Height : 28;
        double left = areaRectangle.Left / scale;
        double top = areaRectangle.Top / scale;
        Rect monitor = GetMonitorBounds(new Point(areaRectangle.Left, areaRectangle.Top));

        // Prefer above the area, left edge flush with the area, then inside its
        // top-left corner when there is no room above. This matches the ShareX
        // 21 area label.
        double panelX = left;
        double panelY = top - panelHeight - 6;

        if (panelY < monitor.Top)
        {
            panelX = left + 6;
            panelY = top + 6;
        }

        panelX = Math.Clamp(panelX, monitor.Left, Math.Max(monitor.Left, monitor.Right - panelWidth));
        panelY = Math.Clamp(panelY, monitor.Top, Math.Max(monitor.Top, monitor.Bottom - panelHeight));

        AvaloniaCanvas.SetLeft(_selectionInfoPanel, panelX);
        AvaloniaCanvas.SetTop(_selectionInfoPanel, panelY);
    }

    /// <summary>
    /// Returns the bounds, in window coordinates (DIPs), of the monitor containing the given image point.
    /// Falls back to the whole window when the point is not on any monitor.
    /// </summary>
    private Rect GetMonitorBounds(Point imagePoint)
    {
        Rect windowBounds = new Rect(Bounds.Size);
        if (_request == null)
        {
            return windowBounds;
        }

        PixelPoint desktopPoint = new PixelPoint(
            _request.ScreenBounds.X + (int)Math.Floor(imagePoint.X),
            _request.ScreenBounds.Y + (int)Math.Floor(imagePoint.Y));
        Screen? screen = Screens.ScreenFromPoint(desktopPoint);
        if (screen == null)
        {
            return windowBounds;
        }

        double scale = Math.Max(1, RenderScaling);
        Rect monitorBounds = new Rect(
            (screen.Bounds.X - _request.ScreenBounds.X) / scale,
            (screen.Bounds.Y - _request.ScreenBounds.Y) / scale,
            screen.Bounds.Width / scale,
            screen.Bounds.Height / scale).Intersect(windowBounds);
        return monitorBounds.Width > 0 && monitorBounds.Height > 0 ? monitorBounds : windowBounds;
    }

    private void PositionPanelNearPointer(Control panel, Point pointer, double offset, Rect area)
    {
        bool isMagnifierPanel = ReferenceEquals(panel, _magnifierPanel);
        double fallbackWidth = isMagnifierPanel ? _magnifierView.Width : 170;
        double fallbackHeight = isMagnifierPanel ? _magnifierView.Height + 53 : 205;
        double width = panel.Bounds.Width > 0 ? panel.Bounds.Width : fallbackWidth;
        double height = panel.Bounds.Height > 0 ? panel.Bounds.Height : fallbackHeight;
        double x = pointer.X + offset;
        double y = pointer.Y + offset;

        if (x + width > area.Right)
        {
            x = pointer.X - width - offset;
        }

        if (y + height > area.Bottom)
        {
            y = pointer.Y - height - offset;
        }

        double targetX = Math.Clamp(x, area.Left, Math.Max(area.Left, area.Right - width));
        double targetY = Math.Clamp(y, area.Top, Math.Max(area.Top, area.Bottom - height));

        if (isMagnifierPanel)
        {
            double scale = Math.Max(1, RenderScaling);
            targetX = Math.Round(targetX * scale) / scale;
            targetY = Math.Round(targetY * scale) / scale;
            _magnifierTransform.X = targetX;
            _magnifierTransform.Y = targetY;
            _magnifierPixelGrid.InvalidateVisual();
        }
        else
        {
            AvaloniaCanvas.SetLeft(panel, targetX);
            AvaloniaCanvas.SetTop(panel, targetY);
        }
    }

    private void RunCaptureAction(RegionCaptureAction action)
    {
        if (_request == null)
        {
            return;
        }

        switch (action)
        {
            case RegionCaptureAction.None:
                break;
            case RegionCaptureAction.CancelCapture:
                CancelCapture();
                break;
            case RegionCaptureAction.RemoveShapeCancelCapture:
                if (!TryRemoveRegionAt(_lastPointerPoint))
                {
                    CancelCapture();
                }
                break;
            case RegionCaptureAction.RemoveShape:
                TryRemoveRegionAt(_lastPointerPoint);
                break;
            case RegionCaptureAction.SwapToolType:
                if (_regionToolActive)
                {
                    ActivateAnnotationTool();
                }
                else
                {
                    ActivateRegionTool();
                }
                break;
            case RegionCaptureAction.CaptureFullscreen:
                Complete(new Rect(0, 0, _imageWidth, _imageHeight), includeWindowInfo: false);
                break;
            case RegionCaptureAction.CaptureActiveMonitor:
                CompleteActiveMonitor();
                break;
            case RegionCaptureAction.CaptureLastRegion:
                CompleteLastRegion();
                break;
        }
    }

    private void CompleteLastRegion()
    {
        if (_request == null || RegionCaptureIntegration.LastRegionRectangle.IsEmpty)
        {
            return;
        }

        IReadOnlyList<DrawingRectangle> lastRegions = RegionCaptureIntegration.LastRegionRectangles.Count > 0
            ? RegionCaptureIntegration.LastRegionRectangles
            : [RegionCaptureIntegration.LastRegionRectangle];
        List<Rect> regions = [];

        foreach (DrawingRectangle lastRegion in lastRegions)
        {
            DrawingRectangle screenRectangle = DrawingRectangle.Intersect(lastRegion, _request.ScreenBounds);
            if (!screenRectangle.IsEmpty)
            {
                regions.Add(new Rect(
                    screenRectangle.X - _request.ScreenBounds.X,
                    screenRectangle.Y - _request.ScreenBounds.Y,
                    screenRectangle.Width,
                    screenRectangle.Height));
            }
        }

        Complete(regions, includeWindowInfo: false);
    }

    private void CompleteActiveMonitor()
    {
        if (_request == null)
        {
            return;
        }

        PixelPoint desktopPoint = new PixelPoint(
            _request.ScreenBounds.X + (int)Math.Round(_lastPointerPoint.X),
            _request.ScreenBounds.Y + (int)Math.Round(_lastPointerPoint.Y));
        Screen? screen = Screens.ScreenFromPoint(desktopPoint);
        if (screen == null)
        {
            return;
        }

        Rect relative = new Rect(
            screen.Bounds.X - _request.ScreenBounds.X,
            screen.Bounds.Y - _request.ScreenBounds.Y,
            screen.Bounds.Width,
            screen.Bounds.Height);
        Complete(RegionSelectionOverlay.Intersect(relative,
            new Rect(0, 0, _imageWidth, _imageHeight)),
            includeWindowInfo: false);
    }

    private void CompleteSelection()
    {
        Complete(GetSelectedRegions());
    }

    private void Complete(Rect selection, bool includeWindowInfo = true)
    {
        Complete([selection], includeWindowInfo);
    }

    /// <summary>
    /// Captures the bounds of <paramref name="selections"/>. With more than one region, pixels outside
    /// every region are transparent, matching multi region mode in the classic region capture.
    /// </summary>
    private void Complete(IReadOnlyList<Rect> selections, bool includeWindowInfo = true)
    {
        if (_closing || _request == null)
        {
            return;
        }

        List<DrawingRectangle> regions = [];

        foreach (Rect selection in selections)
        {
            if (!RegionSelectionOverlay.IsValid(selection))
            {
                continue;
            }

            int left = Math.Clamp((int)Math.Floor(selection.Left), 0, _imageWidth - 1);
            int top = Math.Clamp((int)Math.Floor(selection.Top), 0, _imageHeight - 1);
            int right = Math.Clamp((int)Math.Ceiling(selection.Right), left + 1, _imageWidth);
            int bottom = Math.Clamp((int)Math.Ceiling(selection.Bottom), top + 1, _imageHeight);
            regions.Add(new DrawingRectangle(left, top, right - left, bottom - top));
        }

        if (regions.Count == 0)
        {
            return;
        }

        DrawingRectangle bounds = regions.Aggregate(DrawingRectangle.Union);
        SKBitmap? output = _editorWorkspace.GetSnapshot(new Rect(bounds.X, bounds.Y, bounds.Width, bounds.Height));
        if (output == null)
        {
            CancelCapture();
            return;
        }

        if (regions.Count > 1)
        {
            List<DrawingRectangle> localRegions = regions
                .Select(region => new DrawingRectangle(region.X - bounds.X, region.Y - bounds.Y, region.Width, region.Height))
                .ToList();
            SKBitmap masked = RegionCaptureTasks.ApplyRegionMask(output, localRegions);
            output.Dispose();
            output = masked;
        }

        DrawingRectangle screenRectangle = ToScreenRectangle(bounds);
        WindowInfo? windowInfo = includeWindowInfo ? FindTopLevelWindowInfo(screenRectangle) : null;

        _pendingResult = new AvaloniaRegionCaptureResult(
            output,
            screenRectangle,
            windowInfo,
            _viewModel?.IsDirty == true);
        RegionCaptureIntegration.SetLastRegion(screenRectangle, regions.Select(ToScreenRectangle).ToArray());
        FinishCapture(_pendingResult);
    }

    private DrawingRectangle ToScreenRectangle(DrawingRectangle imageRectangle)
    {
        return new DrawingRectangle(
            _request!.ScreenBounds.X + imageRectangle.X,
            _request.ScreenBounds.Y + imageRectangle.Y,
            imageRectangle.Width,
            imageRectangle.Height);
    }

    private WindowInfo? FindTopLevelWindowInfo(DrawingRectangle selectedRectangle)
    {
        if (_selectedCandidate is { IsWindow: true })
        {
            return _selectedCandidate.WindowInfo;
        }

        // Prefer the window under the cursor (the clicked window), because the selection center can be covered by another window.
        DrawingPoint point = new DrawingPoint(
            _request!.ScreenBounds.X + (int)_lastPointerPoint.X,
            _request.ScreenBounds.Y + (int)_lastPointerPoint.Y);

        if (!selectedRectangle.Contains(point))
        {
            point = new DrawingPoint(
                selectedRectangle.Left + selectedRectangle.Width / 2,
                selectedRectangle.Top + selectedRectangle.Height / 2);
        }

        return _windows.FirstOrDefault(window => window.IsWindow && window.Rectangle.Contains(point))?.WindowInfo;
    }

    private void FinishCapture(AvaloniaRegionCaptureResult? result, Exception? exception = null)
    {
        if (!_captureActive)
        {
            return;
        }

        _captureActive = false;
        _captureCts?.Cancel();
        _captureCts?.Dispose();
        _captureCts = null;
        CancelAllUiaCacheBuilds();
        CancelPressUia();
        _cursorLock?.Dispose();
        _cursorLock = null;

        _keyboardInputEnabled = false;
        _interaction = RegionInteraction.None;
        _resizeNode = null;
        _regionOverlay.SelectionRectangle = default;
        _regionOverlay.HoverRectangle = default;
        _regionOverlay.Regions = Array.Empty<Rect>();
        _regionOverlay.IsSelectionPending = false;
        _regionOverlay.ShowCursorCrosshair = false;
        _regionOverlay.ShowCenterCrosshair = false;
        SetRegionResizeNodesVisible(false);
        _magnifierPanel.IsVisible = false;
        _pointerInfoPanel.IsVisible = false;
        _selectionInfoPanel.IsVisible = false;
        _selectionInfoText.Text = string.Empty;
        _pointerInfoText.Text = string.Empty;
        _editorWorkspace.CancelActiveInteractionOrSelection();

        if (!_workspaceOwnsScreenshot && !_requestScreenshotDisposed)
        {
            _request?.Screenshot.Dispose();
            _requestScreenshotDisposed = true;
        }

        if (!_cursorBitmapInserted && !_requestCursorDisposed)
        {
            _request?.CursorBitmap?.Dispose();
            _requestCursorDisposed = true;
        }

        _lastScreenBounds = _request?.ScreenBounds ?? default;
        _lastScaling = GetInitialScaling();

        Hide();
        _closing = false;
        _openStarted = false;

        if (exception != null)
        {
            _completionSource?.TrySetException(exception);
        }
        else
        {
            _completionSource?.TrySetResult(result);
        }

        _pendingResult = null;
    }

    private void CancelCapture()
    {
        if (!_captureActive)
        {
            return;
        }

        _pendingResult = null;
        FinishCapture(null, _startupException);
    }

    private bool HasValidSelection()
    {
        if (_request == null)
        {
            return false;
        }

        Rect selection = _regionOverlay.SelectionRectangle;
        return selection.Width >= RegionCaptureOptions.MinimumSize &&
            selection.Height >= RegionCaptureOptions.MinimumSize;
    }

    private bool IsMultiRegionMode => _request is { AllowMultipleRegions: true, RegionCaptureOptions.MultiRegionMode: true };

    private bool IsQuickCapture => _request?.RegionCaptureOptions.QuickCapture == true && !IsMultiRegionMode;

    private bool HasAnyRegion() => HasValidSelection() || _regions.Count > 0;

    private List<Rect> GetSelectedRegions()
    {
        List<Rect> regions = [.. _regions];
        if (HasValidSelection())
        {
            regions.Add(_regionOverlay.SelectionRectangle);
        }

        return regions;
    }

    /// <summary>Returns the index of the topmost added region containing the point, or -1.</summary>
    private int FindRegionAt(Point point)
    {
        for (int i = _regions.Count - 1; i >= 0; i--)
        {
            if (_regions[i].Contains(point))
            {
                return i;
            }
        }

        return -1;
    }

    private bool IsPointInAnyRegion(Point point)
    {
        return (HasValidSelection() && _regionOverlay.SelectionRectangle.Contains(point)) || FindRegionAt(point) >= 0;
    }

    /// <summary>In multi region mode, keeps the current selection as an added region before another one starts.</summary>
    private void AddSelectionToRegions()
    {
        if (IsMultiRegionMode && HasValidSelection())
        {
            _regions.Add(_regionOverlay.SelectionRectangle);
            _regionOverlay.Regions = [.. _regions];
        }
    }

    private void RemoveRegion(int index)
    {
        if (index < 0 || index >= _regions.Count)
        {
            return;
        }

        _regions.RemoveAt(index);
        _regionOverlay.Regions = [.. _regions];
        UpdateHover(_lastPointerPoint);
    }

    private bool TryRemoveRegionAt(Point point)
    {
        if (HasValidSelection() && _regionOverlay.SelectionRectangle.Contains(point))
        {
            ClearSelection();
            return true;
        }

        int index = FindRegionAt(point);
        if (index >= 0)
        {
            RemoveRegion(index);
            return true;
        }

        return false;
    }

    private Point ClampPoint(Point point)
    {
        Size size = GetImageSize();
        return new Point(
            Math.Clamp(point.X, 0, size.Width),
            Math.Clamp(point.Y, 0, size.Height));
    }

    private Size GetImageSize()
    {
        return _request == null
            ? default
            : new Size(_imageWidth, _imageHeight);
    }

    private void ConfigureInitialPixelBounds()
    {
        if (_request == null)
        {
            return;
        }

        // Set Position exactly once, while the HWND still has its small initial size, so
        // Win32 selects the DPI of the monitor at the virtual desktop origin. Reassigning
        // Position after the window spans multiple monitors can make MonitorFromWindow
        // select a different monitor and silently change Avalonia's internal scale.
        Position = new PixelPoint(_request.ScreenBounds.X, _request.ScreenBounds.Y);
        ApplyPixelSize();
    }

    private void ApplyPixelSize()
    {
        if (_request == null)
        {
            return;
        }

        double scaling = double.IsFinite(RenderScaling) && RenderScaling > 0 ? RenderScaling : 1;
        Width = _request.ScreenBounds.Width / scaling;
        Height = _request.ScreenBounds.Height / scaling;
    }

    private void UpdatePixelTransforms()
    {
        double scaling = double.IsFinite(RenderScaling) && RenderScaling > 0 ? RenderScaling : 1;
        _regionTransform.LayoutTransform = new ScaleTransform(1 / scaling, 1 / scaling);
        if (_viewModel != null)
        {
            _viewModel.DpiScale = scaling;
            _viewModel.Zoom = 1;
        }
        _regionInputSurface.Cursor = CursorAssetLoader.GetCrosshairCursor(scaling);
        foreach (Border node in _regionResizeNodes.Values)
        {
            node.Cursor = CursorAssetLoader.GetOpenHandCursor(scaling);
        }
    }

    private double GetInitialScaling()
    {
        if (_request == null)
        {
            return 1;
        }

        PixelPoint topLeft = new PixelPoint(_request.ScreenBounds.X, _request.ScreenBounds.Y);
        return Screens.ScreenFromPoint(topLeft)?.Scaling ?? Screens.Primary?.Scaling ?? 1;
    }

    private static byte GetDimAlpha(RegionCaptureOptions options)
    {
        if (options.BackgroundDimStrength <= 0)
        {
            return 0;
        }

        return (byte)Math.Clamp((int)Math.Round(options.BackgroundDimStrength / 100d * 255), 0, 255);
    }

    private static double Distance(Point first, Point second)
    {
        double dx = second.X - first.X;
        double dy = second.Y - first.Y;
        return Math.Sqrt(dx * dx + dy * dy);
    }

    private sealed class UiaCacheBuildState
    {
        public CancellationTokenSource Cts { get; } = new();

        public long StartedTicks { get; } = Environment.TickCount64;

        public int Generation { get; init; }
    }

    private enum RegionInteraction
    {
        None,
        PendingHover,
        Creating,
        Moving,
        Resizing
    }
}
