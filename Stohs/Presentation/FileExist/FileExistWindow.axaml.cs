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
using Stohs.AvaloniaUI.Theming;
using Stohs.HelpersLib;
using Stohs.Localization;
using System;
using System.IO;

namespace Stohs;

public partial class FileExistWindow : Window
{
    private readonly string _originalFileName;
    private readonly string _originalFilePath;
    private readonly string _uniqueFilePath;

    public string FilePath { get; private set; } = string.Empty;

    public FileExistWindow() : this(Path.Combine(Path.GetTempPath(), "Stohs.png"))
    {
    }

    public FileExistWindow(string filePath)
    {
        _originalFilePath = filePath;
        _originalFileName = Path.GetFileNameWithoutExtension(filePath);
        _uniqueFilePath = FileHelpers.GetUniqueFilePath(filePath);

        InitializeComponent();
        RequestedThemeVariant = ThemeManager.GetCurrentTheme();

        ExistingPathText.Text = filePath;
        ToolTip.SetTip(ExistingPathText, filePath);
        NewNameTextBox.Text = _originalFileName;
        NewNameActionTitle.Text = Strings.FileExistWindow_UseNewName;
        OverwriteActionTitle.Text = Strings.FileExistWindow_Overwrite;
        UniqueNameActionTitle.Text = Strings.FileExistWindow_UseUniqueName;
        CancelActionTitle.Text = Strings.FileExistWindow_Cancel;
        OverwriteFileText.Text = Path.GetFileName(filePath);
        ToolTip.SetTip(OverwriteFileText, filePath);
        UniqueNameFileText.Text = Path.GetFileName(_uniqueFilePath);
        ToolTip.SetTip(UniqueNameFileText, _uniqueFilePath);
        UpdateNewNameAction();

        Opened += OnOpened;
    }

    private void OnOpened(object? sender, EventArgs e)
    {
        Activate();
        NewNameTextBox.Focus();
        NewNameTextBox.SelectAll();
    }

    private string GetNewFileName()
    {
        string newFileName = NewNameTextBox.Text ?? string.Empty;
        return string.IsNullOrEmpty(newFileName) ? string.Empty : newFileName + Path.GetExtension(_originalFilePath);
    }

    private void UpdateNewNameAction()
    {
        if (NewNameButton == null)
        {
            return;
        }

        string newName = NewNameTextBox.Text ?? string.Empty;
        string newFileName = GetNewFileName();
        NewNameButton.IsEnabled = !string.IsNullOrEmpty(newName) &&
            !newName.Equals(_originalFileName, StringComparison.OrdinalIgnoreCase) &&
            !File.Exists(Path.Combine(Path.GetDirectoryName(_originalFilePath)!, newFileName));
        NewNameFileText.Text = newFileName;
        ToolTip.SetTip(NewNameFileText, newFileName);
    }

    private void UseNewFileName()
    {
        string newFileName = GetNewFileName();
        if (!string.IsNullOrEmpty(newFileName))
        {
            string newFilePath = Path.Combine(Path.GetDirectoryName(_originalFilePath)!, newFileName);
            if (!File.Exists(newFilePath))
            {
                FilePath = newFilePath;
                Close();
            }
        }
    }

    private void Overwrite()
    {
        FilePath = _originalFilePath;
        Close();
    }

    private void OnNewNameChanged(object? sender, TextChangedEventArgs e) => UpdateNewNameAction();

    private void OnUseNewNameClick(object? sender, RoutedEventArgs e) => UseNewFileName();

    private void OnOverwriteClick(object? sender, RoutedEventArgs e) => Overwrite();

    private void OnUseUniqueNameClick(object? sender, RoutedEventArgs e)
    {
        FilePath = _uniqueFilePath;
        Close();
    }

    private void OnCancelClick(object? sender, RoutedEventArgs e) => Close();

    private void OnWindowKeyDown(object? sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter)
        {
            string newName = NewNameTextBox.Text ?? string.Empty;
            if (!string.IsNullOrEmpty(newName))
            {
                if (newName.Equals(_originalFileName, StringComparison.OrdinalIgnoreCase))
                {
                    Overwrite();
                }
                else
                {
                    UseNewFileName();
                }
            }

            e.Handled = true;
        }
        else if (e.Key == Key.Escape)
        {
            Close();
            e.Handled = true;
        }
    }
}
