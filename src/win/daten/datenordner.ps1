# Nur Windows PowerShell 5.1. Die DACL gilt schon beim Erstellen des Ordners.
$root = '__ROOT__'
$ids = @([System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value)
$ids += Get-ChildItem 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList' |
    Where-Object { $_.PSChildName -match '^S-1-(5-21|12-1)-[0-9-]+$' } |
    ForEach-Object { $_.PSChildName }
foreach ($id in ($ids | Sort-Object -Unique)) {
    $sid = [System.Security.Principal.SecurityIdentifier]::new($id)
    $path = [IO.Path]::Combine($root, $sid.Value)
    if ([IO.Directory]::Exists($path)) { continue }
    $acl = [System.Security.AccessControl.DirectorySecurity]::new()
    # SYSTEM und Administratoren Vollzugriff, Benutzer nur Dateien erstellen und bearbeiten.
    $acl.SetSecurityDescriptorSddlForm("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;;0x1200ab;;;$sid)(A;OIIO;0x13019f;;;$sid)")
    [void][IO.Directory]::CreateDirectory($path, $acl)
}
