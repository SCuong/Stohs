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

using Avalonia.Controls;
using Avalonia.Input;
using Avalonia.Interactivity;
using Avalonia.Threading;
using Stohs.AvaloniaUI.Controls;
using Stohs.AvaloniaUI.Theming;
using Stohs.HelpersLib;
using Stohs.ImageEditor.Integration;
using Stohs.ImageEditor.Presentation.ViewModels;
using Stohs.ImageEditor.Presentation.Views;
using Stohs.Localization;
using Stohs.ScreenCaptureLib;
using Stohs.ScreenCaptureLib.Presentation.RegionCapture;
using System;
using System.Collections.Generic;
using System.Collections.ObjectModel;
using System.Linq;

namespace Stohs;

public partial class TaskSettingsWindow : Window
{
    private TaskSettingsViewModel? _viewModel;
    private IReadOnlyDictionary<string, Control> _pages = new Dictionary<string, Control>();
    private readonly ObservableCollection<NotificationActionItem> _notificationButtonItems = [];
    private Action<List<NotificationActionButton>>? _notificationButtonsSaved;

    private NotificationActionItem? SelectedNotificationButton =>
        NotificationButtonList.SelectedItem as NotificationActionItem;

    public TaskSettingsWindow()
    {
        InitializeComponent();
        RequestedThemeVariant = ThemeManager.GetCurrentTheme();
        NotificationButtonList.ItemsSource = _notificationButtonItems;
        KeyDown += OnWindowKeyDown;
    }

    public TaskSettingsWindow(TaskSettings settings, bool isDefault) : this()
    {
        Title = isDefault
            ? Strings.TaskSettingsWindow_StohsTaskSettings
            : string.Format(Strings.TaskSettingsWindow_StohsTaskSettingsFor0, settings);

        _viewModel = new TaskSettingsViewModel(isDefault);
        DataContext = _viewModel;

        _pages = new TaskSettingsPageBuilder(this, settings, isDefault).BuildPages();
        foreach (Control page in _pages.Values)
        {
            SettingsPages.Children.Add(page);
        }

        _viewModel.SelectedPageChanged += SelectPage;
        SelectPage(_viewModel.SelectedNavigationItem?.Id);

        Opened += (_, _) =>
        {
            Activate();
            Navigation.RefreshFilter();
        };
    }

    internal void NavigateToPage(string pageId) => _viewModel?.SelectPage(pageId);

    internal void RefreshSettingsSearch() => Navigation.RefreshFilter();

    private void SelectPage(string? pageId)
    {
        foreach ((string id, Control page) in _pages)
        {
            page.IsVisible = id == pageId;
        }
    }

    internal void ShowImageEditorToolbarEditor(ImageEditorOptions options)
    {
        ImageEditorIntegration.Initialize();

        ShowToolbarEditor(ToolbarCustomizationItemViewModel.CreateFromOptions(options.ToolbarItems),
            items => options.ToolbarItems = items);
    }

    internal void ShowRegionCaptureToolbarEditor(RegionCaptureOptions options)
    {
        ImageEditorIntegration.Initialize();

        ShowToolbarEditor(RegionCaptureToolbar.CreateItems(options.ToolbarItems),
            items => options.ToolbarItems = items,
            () => RegionCaptureToolbar.CreateItems());
    }

    private void ShowToolbarEditor(
        IReadOnlyList<ToolbarCustomizationItemViewModel> sourceItems,
        Action<List<ImageEditorToolbarItemOptions>> saved,
        Func<IReadOnlyList<ToolbarCustomizationItemViewModel>>? createDefaultItems = null)
    {
        ToolbarCustomizationDialogView view = new();
        view.DataContext = new ToolbarCustomizationDialogViewModel(
            sourceItems,
            items =>
            {
                saved(items.Select(item => item.ToOptions()).ToList());
                HideToolbarEditor();
            },
            HideToolbarEditor,
            createDefaultItems);

        ToolbarEditor.Content = view;
        ToolbarEditorOverlay.IsVisible = true;
    }

    private void HideToolbarEditor()
    {
        ToolbarEditorOverlay.IsVisible = false;
        ToolbarEditor.Content = null;
    }

    private void OnWindowKeyDown(object? sender, KeyEventArgs e)
    {
        if (e.Key != Key.Escape)
        {
            return;
        }

        if (ToolbarEditorOverlay.IsVisible)
        {
            HideToolbarEditor();
            e.Handled = true;
        }
        else if (NotificationButtonsEditorOverlay.IsVisible)
        {
            HideNotificationButtonsEditor();
            e.Handled = true;
        }
    }

    internal void ShowNotificationButtonsEditor(
        IEnumerable<NotificationActionButton>? buttons,
        Action<List<NotificationActionButton>> saved)
    {
        _notificationButtonItems.Clear();
        HashSet<ToastClickAction> addedActions = [];

        foreach (NotificationActionButton button in buttons ?? [])
        {
            if (button != null &&
                Enum.IsDefined(button.Action) &&
                IsSelectableNotificationAction(button.Action) &&
                addedActions.Add(button.Action))
            {
                _notificationButtonItems.Add(new NotificationActionItem(button.Clone()));
            }
        }

        _notificationButtonsSaved = saved;
        NotificationButtonList.SelectedItem = _notificationButtonItems.FirstOrDefault();
        NotificationButtonsEditorOverlay.IsVisible = true;
        UpdateNotificationButtonSelectionState();
        Dispatcher.UIThread.Post(() => NotificationButtonList.Focus(), DispatcherPriority.Input);
    }

    private void HideNotificationButtonsEditor()
    {
        NotificationButtonsEditorOverlay.IsVisible = false;
        _notificationButtonItems.Clear();
        _notificationButtonsSaved = null;
    }

    private void OnAddNotificationButtonClick(object? sender, RoutedEventArgs e)
    {
        HashSet<ToastClickAction> selectedActions = _notificationButtonItems.Select(item => item.Action).ToHashSet();
        List<MenuItem> items = [];

        foreach (ToastClickAction action in Helpers.GetEnums<ToastClickAction>().Where(action =>
            IsSelectableNotificationAction(action) && !selectedActions.Contains(action)))
        {
            MenuItem item = new()
            {
                Header = action.GetLocalizedDescription(),
                Icon = new IconPresenter
                {
                    Icon = NotificationActionButton.GetDefaultIcon(action),
                    FontSize = 15,
                    Width = 18
                }
            };
            item.Click += (_, _) => AddNotificationButton(action);
            items.Add(item);
        }

        if (items.Count > 0)
        {
            ContextMenu menu = new()
            {
                ItemsSource = items,
                Placement = PlacementMode.BottomEdgeAlignedLeft
            };
            menu.Open(NotificationButtonAddButton);
        }
    }

    private void AddNotificationButton(ToastClickAction action)
    {
        NotificationActionItem item = new(new NotificationActionButton(action));
        _notificationButtonItems.Add(item);
        NotificationButtonList.SelectedItem = item;
        UpdateNotificationButtonSelectionState();
    }

    private void OnRemoveNotificationButtonClick(object? sender, RoutedEventArgs e)
    {
        if (SelectedNotificationButton is not { } item)
        {
            return;
        }

        int index = _notificationButtonItems.IndexOf(item);
        _notificationButtonItems.RemoveAt(index);
        NotificationButtonList.SelectedItem = _notificationButtonItems.Count == 0
            ? null
            : _notificationButtonItems[Math.Min(index, _notificationButtonItems.Count - 1)];
        UpdateNotificationButtonSelectionState();
    }

    private void OnMoveNotificationButtonUpClick(object? sender, RoutedEventArgs e) => MoveNotificationButton(-1);

    private void OnMoveNotificationButtonDownClick(object? sender, RoutedEventArgs e) => MoveNotificationButton(1);

    private void MoveNotificationButton(int offset)
    {
        if (SelectedNotificationButton is not { } item)
        {
            return;
        }

        int oldIndex = _notificationButtonItems.IndexOf(item);
        int newIndex = oldIndex + offset;
        if (newIndex < 0 || newIndex >= _notificationButtonItems.Count)
        {
            return;
        }

        _notificationButtonItems.Move(oldIndex, newIndex);
        NotificationButtonList.SelectedItem = item;
        UpdateNotificationButtonSelectionState();
    }

    private static bool IsSelectableNotificationAction(ToastClickAction action) =>
        action != ToastClickAction.Upload;

    private void OnNotificationButtonSelectionChanged(object? sender, SelectionChangedEventArgs e) =>
        UpdateNotificationButtonSelectionState();

    private void UpdateNotificationButtonSelectionState()
    {
        int index = SelectedNotificationButton == null
            ? -1
            : _notificationButtonItems.IndexOf(SelectedNotificationButton);
        NotificationButtonAddButton.IsEnabled = _notificationButtonItems.Count <
            Helpers.GetEnums<ToastClickAction>().Count(IsSelectableNotificationAction);
        NotificationButtonRemoveButton.IsEnabled = index >= 0;
        NotificationButtonMoveUpButton.IsEnabled = index > 0;
        NotificationButtonMoveDownButton.IsEnabled = index >= 0 && index < _notificationButtonItems.Count - 1;
        NotificationButtonsEmptyText.IsVisible = _notificationButtonItems.Count == 0;
    }

    private void OnSaveNotificationButtonsClick(object? sender, RoutedEventArgs e)
    {
        List<NotificationActionButton> buttons =
            _notificationButtonItems.Select(item => item.Definition.Clone()).ToList();
        Action<List<NotificationActionButton>>? saved = _notificationButtonsSaved;
        HideNotificationButtonsEditor();
        saved?.Invoke(buttons);
    }

    private void OnCancelNotificationButtonsClick(object? sender, RoutedEventArgs e) =>
        HideNotificationButtonsEditor();

}

public sealed class NotificationActionItem
{
    public NotificationActionButton Definition { get; }
    public ToastClickAction Action => Definition.Action;
    public string Title => Action.GetLocalizedDescription();
    public string Icon => NotificationActionButton.GetDefaultIcon(Action);

    public NotificationActionItem(NotificationActionButton definition)
    {
        Definition = definition;
    }
}
